//! Gives the Windows executable its icon: Explorer, the Start menu, the
//! taskbar, `domovoi://` links, and the window (Raven takes the first icon).

const ICON: &str = "assets/app-icon.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var_os("CARGO_FEATURE_RAVEN_UI").is_none()
    {
        return;
    }
    // Kept in Git LFS: a checkout without `git lfs pull` holds a pointer file.
    if !std::fs::read(ICON).is_ok_and(|bytes| bytes.starts_with(&[0, 0, 1, 0])) {
        println!("cargo:warning={ICON} is not an icon (run `git lfs pull`); the app gets no icon");
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        .set("FileDescription", "Domovoi")
        .set("ProductName", "Domovoi");
    if let Err(error) = resource.compile() {
        println!("cargo:warning=the app gets no icon: the resource compiler failed ({error})");
    }
}
