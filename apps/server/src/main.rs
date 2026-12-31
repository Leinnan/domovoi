//! The `domovoi-server` executable. Everything is in the library (`lib.rs`).

// The Mac linker says of a debug server this size that a panic unwinds slower
// than it could (its unwind table is over 16 MB). Release builds are far smaller.
#![cfg_attr(debug_assertions, allow(linker_messages))]

fn main() -> std::process::ExitCode {
    domovoi_server::main()
}
