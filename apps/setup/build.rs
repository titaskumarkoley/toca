//! What Windows shows about the installer, and the manifest: no elevation, everything goes into
//! the person's own folders.

fn main() {
    println!("cargo:rerun-if-changed=setup.exe.manifest");
    println!("cargo:rerun-if-changed=../toca/toca.ico");
    // `Name <mail>`, from the workspace's Cargo.toml.
    let author = std::env::var("CARGO_PKG_AUTHORS").expect("cargo says who made Toca");
    let author = author.split(" <").next().unwrap_or_default();
    winresource::WindowsResource::new()
        .set_icon("../toca/toca.ico")
        .set_manifest_file("setup.exe.manifest")
        .set("ProductName", "Toca")
        .set("FileDescription", "Toca Setup")
        .set("CompanyName", author)
        .set(
            "LegalCopyright",
            &format!("© 2026 {author}. MIT or Apache-2.0"),
        )
        .compile()
        .expect("rc.exe from the Windows SDK makes the resources");
}
