//! Puts the icon and the name into the Windows program.
fn main() {
    println!("cargo::rerun-if-changed=assets/windows/ghostify.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/windows/ghostify.ico")
        .set("ProductName", "Ghostify")
        .set("FileDescription", "Ghostify");
    if let Err(error) = resource.compile() {
        println!("cargo::warning=Built without its icon: {error}");
    }
}
