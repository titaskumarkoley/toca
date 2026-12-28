//! What Windows shows about the program: the manifest (Per-Monitor V2 DPI awareness, so every
//! coordinate is a physical pixel; UTF-8 code page; no elevation), the icon, and the name and
//! version in the file's properties and in Task Manager.

fn main() {
    for file in ["toca.exe.manifest", "toca.ico"] {
        println!("cargo:rerun-if-changed={file}");
    }
    // `Name <mail>`, from the workspace's Cargo.toml.
    let author = std::env::var("CARGO_PKG_AUTHORS").expect("cargo says who made Toca");
    let author = author.split(" <").next().unwrap_or_default();
    winresource::WindowsResource::new()
        .set_icon("toca.ico")
        .set_manifest_file("toca.exe.manifest")
        .set("ProductName", "Toca")
        .set("FileDescription", "Toca")
        .set("CompanyName", author)
        .set(
            "LegalCopyright",
            &format!("© 2026 {author}. MIT or Apache-2.0"),
        )
        .compile()
        .expect("rc.exe from the Windows SDK makes the resources");
}
