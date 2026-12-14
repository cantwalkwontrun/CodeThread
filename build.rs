use resvg::{tiny_skia, usvg};
use std::{env, path::PathBuf};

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

    // The wordmark is outlined, so no installed fonts are needed.
    let tree = usvg::Tree::from_data(
        include_bytes!("assets/CodeThread-logo.svg"),
        &usvg::Options::default(),
    )
    .unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(536, 128).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(0.4, 0.4),
        &mut pixmap.as_mut(),
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    pixmap.save_png(out.join("logo.png")).unwrap();
}
