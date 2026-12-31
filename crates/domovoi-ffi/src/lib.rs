//! `domovoi_core` as the native shells link it (boltffi): the core itself, the
//! local server's sign-in, the iroh bridge and the artifact preview.

boltffi::scaffolding!();

mod artifacts;
mod bridge;
mod local;
#[cfg(feature = "remote")]
mod remote;

pub use artifacts::*;
pub use bridge::CoreFfi;
pub use local::*;
#[cfg(feature = "remote")]
pub use remote::*;
