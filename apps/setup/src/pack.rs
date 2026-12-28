//! Makes `dist/toca-setup.exe`:
//!
//! ```text
//! cargo install cargo-about --locked
//! cargo run --release -p toca-setup --bin pack
//! ```
//!
//! `TOCA_SIGN` is a command that signs the file it is given last. Without it nothing is signed,
//! and Windows warns people about a program it does not know.

mod files;

use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};
use windows::core::HSTRING;

fn run(c: &mut Command) {
    let end = c.status().unwrap_or_else(|e| panic!("{c:?}: {e}"));
    assert!(end.success(), "{c:?} failed");
}

fn sign(file: &Path) {
    let Ok(command) = std::env::var("TOCA_SIGN") else {
        return;
    };
    let mut words = command.split_whitespace();
    if let Some(program) = words.next() {
        run(Command::new(program).args(words).arg(file));
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("this crate is in the workspace");
    // Without the \\?\ that not every program understands.
    let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
    let cargo = || {
        let mut c = Command::new("cargo");
        c.current_dir(&root);
        c
    };
    // First, because it needs a tool of its own, and the build takes minutes. Into a file,
    // because that tool refuses to print when PowerShell started it.
    run(cargo().args([
        "about",
        "generate",
        "--locked",
        "-c",
        "packaging/about.toml",
        "-m",
        "apps/toca/Cargo.toml",
        "-o",
        "target/Licences.html",
        "packaging/about.hbs",
    ]));

    // Rust writes the path of every library into a program, and with it the name of the person who
    // built it. The C code in the encryption library does so too; that part stays.
    let home = std::env::var("USERPROFILE").expect("Windows says where the home folder is");
    let nameless = format!("--remap-path-prefix={home}=~");
    let nameless = format!("target.'cfg(windows)'.rustflags=[{nameless:?}]");
    run(cargo().args([
        "build",
        "--config",
        &nameless,
        "--release",
        "--locked",
        "-p",
        "toca",
        "-p",
        "toca-setup",
    ]));

    let built = root.join("target/release");
    let setup = built.join("toca-setup.exe");
    let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let all = files::FILES
        .iter()
        .map(|&name| {
            let bytes = match name {
                "Licences.html" => read(&root.join("target").join(name)),
                "uninstall.exe" => {
                    sign(&setup);
                    read(&setup)
                }
                "toca.exe" => {
                    sign(&built.join(name));
                    read(&built.join(name))
                }
                _ => read(&built.join(name)),
            };
            println!("{name}: {} KB", bytes.len() / 1024);
            (name.to_string(), bytes)
        })
        .collect();
    let packed = files::pack(&all).expect("Windows packs the files");

    let dist = root.join("dist");
    std::fs::create_dir_all(&dist).expect("a folder for the installer");
    let out = dist.join("toca-setup.exe");
    std::fs::copy(&setup, &out).expect("the installer starts as a copy of the uninstaller");
    // SAFETY: the file is ours and `packed` lives until the update has ended.
    unsafe {
        let h = BeginUpdateResourceW(&HSTRING::from(out.as_path()), false).expect("a program");
        let (at, len) = (Some(packed.as_ptr().cast()), packed.len() as u32);
        UpdateResourceW(h, files::KIND, files::NAME, 0, at, len).expect("room for the files");
        EndUpdateResourceW(h, false).expect("the files are written into the installer");
    }
    sign(&out);
    println!("{}: {} KB", out.display(), read(&out).len() / 1024);
}
