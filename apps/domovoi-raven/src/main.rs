// Release builds on Windows open no console window beside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod desktop;

fn main() -> std::process::ExitCode {
    match desktop::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Domovoi Raven: {error}");
            // Nobody reads the stderr of an app started from the Start menu.
            #[cfg(all(windows, not(debug_assertions)))]
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Domovoi Raven")
                .set_description(format!("Domovoi could not start: {error}"))
                .show();
            std::process::ExitCode::FAILURE
        }
    }
}
