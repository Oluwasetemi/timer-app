//! Windows builds embed the app icon and version details in the executable.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icons/icon.ico")
            .set("ProductName", "Timer App")
            .set("FileDescription", "Timer App")
            .compile()
            .expect("failed to embed Windows resources");
    }
}
