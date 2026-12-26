//! Icon, version information and the manifest that asks for administrator rights.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-env-changed=SHADOWBROWSER_AS_INVOKER");

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico")
        .set("ProductName", "ShadowBrowser")
        .set("FileDescription", "ShadowBrowser");
    if let Err(e) = res.compile() {
        println!("cargo:warning=no icon or version resource: {e}");
    }

    // Only the program gets the manifest. Test executables must start without elevation.
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    // For trying the window during development without a UAC prompt.
    let level = if std::env::var_os("SHADOWBROWSER_AS_INVOKER").is_some() {
        "asInvoker"
    } else {
        "requireAdministrator"
    };
    for arg in [
        "/MANIFEST:EMBED".to_owned(),
        format!("/MANIFESTINPUT:{dir}\\assets\\app.manifest"),
        format!("/MANIFESTUAC:level='{level}' uiAccess='false'"),
    ] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
