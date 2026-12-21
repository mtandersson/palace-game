//! Embeds the Palace icon in the Windows executable for Explorer and shortcuts.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(standard_network)");
    println!("cargo::rerun-if-changed=assets/neural");
    if std::path::Path::new("assets/neural/standard.palnet").is_file() {
        println!("cargo::rustc-cfg=standard_network");
    }
    println!("cargo::rerun-if-changed=packaging/windows/palace.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new().set_icon("packaging/windows/palace.ico").compile().expect("embed the Windows icon");
    }
}
