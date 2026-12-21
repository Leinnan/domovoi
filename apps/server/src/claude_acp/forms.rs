//! Claude's questions (`AskUserQuestion`), which the adapter asks as a form:
//! an `elicitation/create` request whose schema has, for question `n`, a
//! `question_<n>` choice (one of its options, or several) and a
//! `question_<n>_custom` text for an answer of the user's own.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the adapter's form schema and the answer it takes, in its format"
)]

use crate::orchestration::commands::Answers;
use domovoi_model::typed::{QuestionOption, UserInputQuestion};
use serde_json::{Map, Value, json};

/// The question numbers of a form's schema, in order.
fn numbers(properties: &Map<String, Value>) -> Vec<u32> {
    let mut found: Vec<u32> = properties
        .keys()
        .filter_map(|key| key.strip_prefix("question_")?.parse().ok())
        .collect();
    found.sort_unstable();
    found
}

fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// The options a question's property offers: one of them, or several.
fn choices(property: &Value) -> &[Value] {
    let listed = if property["type"] == "array" {
        &property["items"]["anyOf"]
    } else {
        &property["oneOf"]
    };
    listed.as_array().map_or(&[], Vec::as_slice)
}

fn labels(property: &Value) -> Vec<&str> {
    choices(property)
        .iter()
        .filter_map(|option| text(&option["const"]))
        .collect()
}

/// The form's questions as the thread asks them; none for a form that is not
/// Claude's questions (anything else is declined).
pub fn questions(params: &Value) -> Vec<UserInputQuestion> {
    let Some(properties) = params["requestedSchema"]["properties"].as_object() else {
        return vec![];
    };
    let numbers = numbers(properties);
    let alone = numbers.len() == 1;
    numbers
        .into_iter()
        .filter_map(|n| {
            let property = &properties[&format!("question_{n}")];
            let options: Vec<QuestionOption> = choices(property)
                .iter()
                .filter_map(|option| {
                    let label = text(&option["const"])?;
                    Some(QuestionOption {
                        label: text(&option["title"]).unwrap_or(label).to_owned(),
                        description: text(&option["description"]).unwrap_or(label).to_owned(),
                        // What is sent back, when the shown name differs from it.
                        value: text(&option["title"])
                            .filter(|title| *title != label)
                            .map(|_| label.to_owned()),
                        preview: option["_meta"]["_claude/askUserQuestionOption"]["preview"]
                            .as_str()
                            .map(str::to_owned),
                    })
                })
                .collect();
            let header = text(&property["title"])
                .map_or_else(|| format!("Question {}", n + 1), str::to_owned);
            // A form of one question has its words as the form's message.
            let question = text(&property["description"])
                .or_else(|| text(&params["message"]).filter(|_| alone))
                .map_or_else(|| header.clone(), str::to_owned);
            Some(UserInputQuestion {
                id: format!("question_{n}"),
                header,
                question,
                options,
                multi_select: Some(property["type"] == "array"),
                allow_custom_answer: (!properties.contains_key(&format!("question_{n}_custom")))
                    .then_some(false),
                initial_answer: None,
                required: None,
                url: None,
            })
        })
        .collect()
}

/// The user's answers (by question id, each as the client gave it: a choice,
/// several, or words of their own) as the form's accepted content.
pub fn answer(params: &Value, answers: &Answers) -> Value {
    let empty = Map::new();
    let properties = params["requestedSchema"]["properties"]
        .as_object()
        .unwrap_or(&empty);
    let mut content = Map::new();
    for n in numbers(properties) {
        let (key, custom_key) = (format!("question_{n}"), format!("question_{n}_custom"));
        let property = &properties[&key];
        let offered = labels(property);
        let given: Vec<&str> = match answers.get(&key) {
            Some(Value::String(one)) => vec![one.as_str()],
            Some(Value::Array(several)) => several.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let given: Vec<&str> = given
            .into_iter()
            .map(str::trim)
            .filter(|answer| !answer.is_empty())
            .collect();
        let (chosen, own): (Vec<&str>, Vec<&str>) = given
            .into_iter()
            .partition(|answer| offered.contains(answer));
        if property["type"] == "array" {
            if !chosen.is_empty() {
                content.insert(key.clone(), json!(chosen));
            }
        } else if let Some(first) = chosen.first() {
            content.insert(key.clone(), json!(first));
        }
        if !own.is_empty() {
            // Words of the user's own go in the question's text field; a form
            // without one takes them as the answer itself.
            let target = if properties.contains_key(&custom_key) {
                custom_key
            } else {
                key
            };
            content
                .entry(target)
                .or_insert_with(|| json!(own.join(", ")));
        }
    }
    json!({ "action": "accept", "content": content })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The form the adapter asks for two questions (as 0.113.0 builds it).
    fn form() -> Value {
        json!({ "mode": "form", "sessionId": "s1", "toolCallId": "toolu_01Q", "message": "Please answer the following questions.",
            "requestedSchema": { "type": "object", "properties": {
                "question_0": { "type": "string", "title": "DB", "description": "Which database?", "oneOf": [
                    { "const": "Postgres", "title": "Postgres", "description": "Relational", "_meta": { "_claude/askUserQuestionOption": { "preview": "CREATE TABLE" } } },
                    { "const": "SQLite", "title": "SQLite" }] },
                "question_0_custom": { "type": "string", "title": "Other", "description": "Type your own answer" },
                "question_1": { "type": "array", "title": "Features", "description": "Which features?", "items": { "anyOf": [{ "const": "Auth", "title": "Auth" }, { "const": "Billing", "title": "Billing" }] } },
                "question_1_custom": { "type": "string", "title": "Other" } } } })
    }

    #[test]
    fn a_form_s_questions_are_asked_with_their_options() {
        let asked = questions(&form());
        assert_eq!(
            asked
                .iter()
                .map(|q| (
                    q.id.as_str(),
                    q.header.as_str(),
                    q.question.as_str(),
                    q.multi_select
                ))
                .collect::<Vec<_>>(),
            [
                ("question_0", "DB", "Which database?", Some(false)),
                ("question_1", "Features", "Which features?", Some(true)),
            ]
        );
        assert_eq!(
            asked[0]
                .options
                .iter()
                .map(|o| (
                    o.label.as_str(),
                    o.description.as_str(),
                    o.preview.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                ("Postgres", "Relational", Some("CREATE TABLE")),
                ("SQLite", "SQLite", None),
            ]
        );
        assert_eq!(
            (asked[0].allow_custom_answer, asked[1].options.len()),
            (None, 2),
            "an answer of the user's own is taken"
        );
        // One question: its words are the form's message, and it has no description.
        let one = json!({ "mode": "form", "message": "Delete it?", "requestedSchema": { "properties": { "question_0": { "type": "string", "oneOf": [{ "const": "Yes" }, { "const": "No" }] } } } });
        let asked = questions(&one);
        assert_eq!(
            (
                asked[0].question.as_str(),
                asked[0].header.as_str(),
                asked[0].allow_custom_answer
            ),
            ("Delete it?", "Question 1", Some(false))
        );
        // Ten questions stay in their order (`question_10` after `question_9`).
        let mut many = Map::new();
        for n in 0..11 {
            many.insert(format!("question_{n}"), json!({ "type": "string", "description": format!("q{n}"), "oneOf": [{ "const": "a" }] }));
        }
        let asked = questions(&json!({ "requestedSchema": { "properties": many } }));
        assert_eq!(
            asked
                .iter()
                .map(|q| q.question.as_str())
                .collect::<Vec<_>>(),
            [
                "q0", "q1", "q2", "q3", "q4", "q5", "q6", "q7", "q8", "q9", "q10"
            ]
        );
        assert!(questions(&json!({ "mode": "form", "requestedSchema": { "properties": { "name": { "type": "string" } } } })).is_empty(), "not Claude's questions");
    }

    #[test]
    fn answers_are_sent_as_the_form_takes_them() {
        let given = |answers: Value| answer(&form(), answers.as_object().unwrap());
        assert_eq!(
            given(json!({ "question_0": "Postgres", "question_1": ["Auth", "Billing"] })),
            json!({ "action": "accept", "content": { "question_0": "Postgres", "question_1": ["Auth", "Billing"] } })
        );
        assert_eq!(
            given(json!({ "question_0": "MySQL, the old one", "question_1": ["Auth", "Search"] })),
            json!({ "action": "accept", "content": { "question_0_custom": "MySQL, the old one", "question_1": ["Auth"], "question_1_custom": "Search" } }),
            "words of the user's own go in the text field"
        );
        assert_eq!(
            given(json!({ "question_0": ["SQLite"], "question_1": null })),
            json!({ "action": "accept", "content": { "question_0": "SQLite" } })
        );
        assert_eq!(
            given(json!({ "question_0": "  ", "other": "x" })),
            json!({ "action": "accept", "content": {} }),
            "nothing answered is no answer, not an empty one"
        );
        let no_custom = json!({ "requestedSchema": { "properties": { "question_0": { "type": "string", "oneOf": [{ "const": "Yes" }] } } } });
        assert_eq!(
            answer(
                &no_custom,
                json!({ "question_0": "Maybe" }).as_object().unwrap()
            )["content"],
            json!({ "question_0": "Maybe" })
        );
    }
}
