//! Gives the Windows program its icon.

fn main() {
    println!("cargo:rerun-if-changed=assets/cadget.ico");
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    // Only with the tools of MSVC, which releases are built with.
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        winresource::WindowsResource::new()
            .set_icon("assets/cadget.ico")
            .set("ProductName", "Cadget")
            .set("FileDescription", "Cadget")
            .compile()
            .expect("the icon is added to the program");
    }
}
