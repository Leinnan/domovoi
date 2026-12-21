//! Copying text to the device's clipboard.
//!
//! The core works out what a row's "Copy Changed Lines" says (the same text
//! an opened diff shows) and asks the shell once, without keeping the diff's
//! lines in the model.

use crux_core::capability::Operation;
use facet::Facet;
use serde::{Deserialize, Serialize};

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CopyOperation {
    pub text: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum CopyOutput {
    Copied,
}

impl Operation for CopyOperation {
    type Output = CopyOutput;
}
