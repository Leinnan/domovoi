//! Generates the types shells use to talk to the core: Swift (`App` package)
//! for the Apple apps, Kotlin (`com.crayen.domovoi.app`) for Android.

use anyhow::{Result, bail};
use clap::Parser;
use crux_core::type_generation::facet::{Config, TypeRegistry};
use domovoi_core::delta::FfiApp;
use mev_crux_codegen::SwiftCodegen;
use std::path::PathBuf;

#[derive(Parser)]
struct Args {
    /// Where the Swift `App` package goes.
    #[arg(short, long)]
    output_dir: Option<PathBuf>,
    /// Where the Kotlin sources (and their Gradle module) go.
    #[arg(long)]
    kotlin: Option<PathBuf>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.output_dir.is_none() && args.kotlin.is_none() {
        bail!("pass --output-dir (Swift) and/or --kotlin");
    }
    let registry = TypeRegistry::new()
        .register_app::<FfiApp>()?
        .register_type::<domovoi_core::view::PanelView>()?
        .build()?;
    if let Some(dir) = &args.output_dir {
        let output = SwiftCodegen::new("App", dir)
            .install_zero_copy_serde(true)
            .optimize_serde_target(true)
            .emit_requests_extension(true)
            // Read by the `just` recipes that build the FFI library.
            .fingerprint_txt(dir.join("schema-fingerprint.txt"))
            .run(&registry)?;
        println!("Swift schema fingerprint: {}", output.fingerprint);
    }
    if let Some(dir) = &args.kotlin {
        registry.kotlin(&Config::builder("com.crayen.domovoi.app", dir).build())?;
    }
    Ok(())
}
