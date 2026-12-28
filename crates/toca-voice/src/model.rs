//! The speech model on disk: where it lives, whether it is there, and the download.
//!
//! The files come from one fixed revision, so they can never change, and each is checked
//! against its SHA-256 before it is used. A download that breaks off, or is stopped, goes on
//! from the same byte the next time.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::{Result, err};

struct ModelFile {
    name: &'static str,
    bytes: u64,
    sha256: &'static str,
}

/// NVIDIA Parakeet TDT 0.6B v3 (CC BY 4.0), int8: English and 24 more European languages.
pub const NAME: &str = "parakeet-tdt-0.6b-v3-int8";
const FROM: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/1b9656b62082e659d631466eedad15e7fa75b2e0";
const FILES: [ModelFile; 4] = [
    ModelFile {
        name: "tokens.txt",
        bytes: 93_939,
        sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
    },
    ModelFile {
        name: "decoder.int8.onnx",
        bytes: 11_845_274,
        sha256: "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
    },
    ModelFile {
        name: "joiner.int8.onnx",
        bytes: 6_355_277,
        sha256: "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
    },
    ModelFile {
        name: "encoder.int8.onnx",
        bytes: 653_312_901,
        sha256: "75746d7d8c3c386eb12e4a853f97bc821c577f2635aba078777ed3466c5dfd2f",
    },
];
/// Size of the whole download.
pub const BYTES: u64 = FILES[0].bytes + FILES[1].bytes + FILES[2].bytes + FILES[3].bytes;

/// How many times in a row a connection may fail without a byte arriving.
const TRIES: u32 = 6;
/// A connection that has not finished after this long is opened again where it stopped.
const PATIENCE: Duration = Duration::from_secs(120);

/// Where the model is, or would be.
pub fn dir() -> Option<PathBuf> {
    toca_config::paths::data_dir().map(|d| d.join("models").join(NAME))
}

/// The model's folder, if all of it is there.
pub fn installed() -> Option<PathBuf> {
    dir().filter(|d| FILES.iter().all(|f| complete(d, f)))
}

fn complete(dir: &Path, f: &ModelFile) -> bool {
    fs::metadata(dir.join(f.name)).is_ok_and(|m| m.len() == f.bytes)
}

/// Downloads what is missing. `progress(done, total)` is called as bytes arrive. Setting
/// `cancel` stops it; what has arrived is kept for the next try.
pub fn install(mut progress: impl FnMut(u64, u64), cancel: &AtomicBool) -> Result<PathBuf> {
    let dir = dir().ok_or_else(|| err("Windows gave no folder to keep the model in."))?;
    fs::create_dir_all(&dir)
        .map_err(|e| err(format!("Could not make the folder {}: {e}", dir.display())))?;
    let mut before = 0;
    for f in &FILES {
        if !complete(&dir, f) {
            fetch(&dir, f, |n| progress(before + n, BYTES), cancel)?;
        }
        before += f.bytes;
        progress(before, BYTES);
    }
    Ok(dir)
}

fn fetch(dir: &Path, f: &ModelFile, mut at: impl FnMut(u64), cancel: &AtomicBool) -> Result<()> {
    let part = dir.join(format!("{}.part", f.name));
    let disk = |e: io::Error| match e.kind() {
        io::ErrorKind::StorageFull => err("There is not enough free space on the disk."),
        _ => err(format!("Could not write the speech model: {e}")),
    };
    let mut buf = vec![0u8; 256 << 10];
    let mut hash = Sha256::new();
    let mut done = 0;
    if let Ok(mut old) = File::open(&part) {
        loop {
            let n = old.read(&mut buf).map_err(disk)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            done += n as u64;
        }
    }
    if done > f.bytes {
        let _ = fs::remove_file(&part);
        (done, hash) = (0, Sha256::new());
    }
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part)
        .map_err(disk)?;
    let mut failed = 0;
    while done < f.bytes {
        let from = done;
        let broke = match open(f.name, done) {
            Ok(mut body) => loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(err("Stopped. The download goes on from here next time."));
                }
                match body.read(&mut buf) {
                    Ok(0) => break "the connection closed early".to_string(),
                    Ok(n) => {
                        out.write_all(&buf[..n]).map_err(disk)?;
                        hash.update(&buf[..n]);
                        done += n as u64;
                        at(done.min(f.bytes));
                        if done >= f.bytes {
                            break String::new();
                        }
                    }
                    Err(e) => break e.to_string(),
                }
            },
            Err(e) => e,
        };
        if done >= f.bytes {
            break;
        }
        failed = if done > from { 1 } else { failed + 1 };
        tracing::warn!("speech model: {broke}, {done} bytes in");
        if failed >= TRIES {
            return Err(err(
                "The download stopped. Check the internet connection, then try again. It goes on where it left off.",
            ));
        }
        // Looks at `cancel` while it waits, a little longer each time.
        for _ in 0..(5 << failed) {
            if cancel.load(Ordering::Relaxed) {
                return Err(err("Stopped. The download goes on from here next time."));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    drop(out);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if done != f.bytes || got != f.sha256 {
        let _ = fs::remove_file(&part);
        return Err(err(
            "The download was damaged on the way, so it was thrown away. Try again.",
        ));
    }
    fs::rename(&part, dir.join(f.name)).map_err(disk)
}

/// The file from byte `from` on.
fn open(name: &str, from: u64) -> std::result::Result<impl Read, String> {
    let mut req = ureq::get(format!("{FROM}/{name}"));
    if from > 0 {
        req = req.header("Range", format!("bytes={from}-"));
    }
    let answer = req
        .config()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(PATIENCE))
        .build()
        .call()
        .map_err(|e| e.to_string())?;
    if from > 0 && answer.status() != 206 {
        return Err("the server cannot go on from the middle".into());
    }
    Ok(answer
        .into_body()
        .into_with_config()
        .limit(u64::MAX)
        .reader())
}

/// Takes the model off the disk.
pub fn uninstall() -> Result<()> {
    match dir() {
        Some(d) if d.exists() => fs::remove_dir_all(&d)
            .map_err(|e| err(format!("Could not delete {}: {e}", d.display()))),
        _ => Ok(()),
    }
}
