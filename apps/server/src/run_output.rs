//! The result a message asks of a turn as data: a JSON Schema on the run,
//! instructions in its prompt, and what the agent submits checked against it
//! (T3's `runOutput.ts`).

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the caller's own JSON Schema, and a value of the shape it describes"
)]

use crate::orchestration::commands::Orchestrator;
use crate::orchestration::events::Origin;
use crate::time_fmt::iso_now;
use domovoi_model::typed::{EventBody, RunOutputSubmitted};
use domovoi_model::typed::{Run, RunOutput};
use serde_json::{Map, Value, json};

/// The schema goes with the run to every client, and into the prompt.
const MAX_SCHEMA_CHARS: usize = 32_000;
/// The result is kept on the run, which every client of the thread holds.
const MAX_OUTPUT_CHARS: usize = 200_000;
const MAX_REJECTION_CHARS: usize = 2_000;

/// Nothing outside the schema is read for it, and a pattern takes time in
/// proportion to the text it looks at.
fn compile(schema: &Map<String, Value>) -> Result<jsonschema::Validator, String> {
    jsonschema::options()
        .with_pattern_options(jsonschema::PatternOptions::regex())
        .build(&Value::Object(schema.clone()))
        .map_err(|error| clipped(&error.to_string()))
}

fn clipped(text: &str) -> String {
    text.chars().take(MAX_REJECTION_CHARS).collect()
}

/// Why a schema cannot be asked for.
pub fn check_schema(schema: &Map<String, Value>) -> Result<(), String> {
    let size = serde_json::to_string(schema).map_or(usize::MAX, |text| text.chars().count());
    if size > MAX_SCHEMA_CHARS {
        return Err(format!(
            "The output schema is larger than {MAX_SCHEMA_CHARS} characters."
        ));
    }
    compile(schema)
        .map(|_| ())
        .map_err(|why| format!("The output schema is not a usable JSON Schema: {why}"))
}

/// Put after the message: the shape of the result, and how to hand it back.
pub fn instructions(schema: &Map<String, Value>) -> String {
    format!(
        "A program reads the result of this turn, not a person.\nWhen the work is done, call Domovoi's `submit_output` tool once with `json` set to JSON text matching this JSON Schema:\n{}\nIf you could not finish, still submit, with the fields that say so. A rejected submission names what did not fit: correct it and submit again.",
        Value::Object(schema.clone())
    )
}

/// What was submitted, if it fits.
fn accepted(schema: &Map<String, Value>, text: &str) -> Result<Value, String> {
    if text.chars().count() > MAX_OUTPUT_CHARS {
        return Err(format!(
            "The result is larger than {MAX_OUTPUT_CHARS} characters."
        ));
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|why| format!("`json` is not valid JSON text: {why}"))?;
    let problems: Vec<String> = compile(schema)?
        .iter_errors(&value)
        .take(20)
        .map(|error| match error.instance_path().as_str() {
            "" => error.to_string(),
            path => format!("{path}: {error}"),
        })
        .collect();
    if problems.is_empty() {
        return Ok(value);
    }
    Err(clipped(&format!(
        "The result does not match the schema.\n{}",
        problems.join("\n")
    )))
}

/// A run's result as a tool reports it; null when none was asked for.
pub fn report(run: Option<&Run>) -> Value {
    match run {
        Some(Run {
            output: Some(output),
            ..
        }) => json!({ "submitted": true, "value": output.value }),
        Some(run) if run.output_schema.is_some() => json!({ "submitted": false }),
        _ => Value::Null,
    }
}

impl Orchestrator {
    /// Keeps the result the thread's running turn returns, if it fits what
    /// was asked of it; the run's id, or what to correct.
    pub async fn submit_output(&self, thread_id: &str, text: &str) -> Result<String, String> {
        let _guard = self.lock_thread(thread_id).await;
        let runs = self
            .store()
            .records::<Run>(thread_id)
            .map_err(|e| e.to_string())?;
        let run = crate::mcp::active_run(&runs).ok_or("No turn is running.")?;
        let schema = run
            .output_schema
            .as_ref()
            .ok_or("This turn was not asked for a result as data: answer in your reply.")?;
        let submitted = RunOutputSubmitted {
            run_id: run.id.clone(),
            output: RunOutput {
                value: accepted(schema, text)?,
                submitted_at: iso_now().into(),
            },
        };
        self.store()
            .append_event(
                thread_id,
                EventBody::RunOutputSubmitted(submitted),
                &Origin {
                    provider_instance_id: Some(run.provider_instance_id.as_str().to_owned()),
                    ..Origin::default()
                },
            )
            .map_err(|e| e.to_string())?;
        Ok(run.id.as_str().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn a_result_is_kept_only_when_it_fits() {
        let asked = schema(json!({
            "type": "object", "required": ["passed"], "additionalProperties": false,
            "properties": { "passed": { "type": "boolean" }, "notes": { "type": "string" } },
        }));
        check_schema(&asked).unwrap();
        assert_eq!(
            accepted(&asked, r#"{"passed":true}"#).unwrap(),
            json!({ "passed": true })
        );
        let why = accepted(&asked, r#"{"passed":"yes","more":1}"#).unwrap_err();
        assert!(why.contains("/passed") && why.contains("more"), "{why}");
        assert!(
            accepted(&asked, "passed")
                .unwrap_err()
                .contains("not valid JSON")
        );
        assert!(instructions(&asked).contains(r#""passed""#));
    }

    #[test]
    fn a_schema_reads_nothing_outside_itself() {
        for outside in ["https://example.com/a.json", "file:///etc/hosts"] {
            assert!(
                check_schema(&schema(json!({ "$ref": outside }))).is_err(),
                "{outside}"
            );
        }
        check_schema(&schema(
            json!({ "$ref": "#/$defs/a", "$defs": { "a": { "type": "string" } } }),
        ))
        .unwrap();
        assert!(check_schema(&schema(json!({ "type": "nothing" }))).is_err());
        let long = "x".repeat(MAX_SCHEMA_CHARS);
        assert!(check_schema(&schema(json!({ "description": long }))).is_err());
    }
}
