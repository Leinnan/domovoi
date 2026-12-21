//! Provider-predicted follow-up prompts (`OrchestrationV2PromptSuggestion`).
//! Suggestions belong to the completed run that produced them and are never
//! stored with the thread.

use super::ids::RunId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSuggestion {
    pub run_id: RunId,
    pub text: String,
}
