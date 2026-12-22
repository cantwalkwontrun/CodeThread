use std::env;

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/CodeThread.ico")
            .set("ProductName", "CodeThread")
            .set("FileDescription", "CodeThread")
            .set("OriginalFilename", "CodeThread.exe")
            .compile()
            .expect("Could not embed the CodeThread icon");
    }
}
