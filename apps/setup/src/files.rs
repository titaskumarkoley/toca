//! The files of Toca in one piece, packed by Windows' own compression.

use windows::Win32::Storage::Compression::{
    COMPRESS_ALGORITHM_LZMS, COMPRESSOR_HANDLE, CloseCompressor, CloseDecompressor, Compress,
    CreateCompressor, CreateDecompressor, DECOMPRESSOR_HANDLE, Decompress,
};
use windows::core::{PCWSTR, w};

/// What is in the folder of an installed Toca.
pub const FILES: [&str; 5] = [
    "toca.exe",
    "sherpa-onnx-c-api.dll",
    "onnxruntime.dll",
    "Licences.html",
    "uninstall.exe",
];

/// Where the installer keeps them: a resource of plain data.
pub const NAME: PCWSTR = w!("FILES");
pub const KIND: PCWSTR = PCWSTR(10 as *const u16);

type Files = Vec<(String, Vec<u8>)>;

#[allow(dead_code, reason = "only `pack` packs")]
pub fn pack(files: &Files) -> windows::core::Result<Vec<u8>> {
    let mut all = Vec::new();
    for (name, bytes) in files {
        all.extend((name.len() as u32).to_le_bytes());
        all.extend(name.as_bytes());
        all.extend((bytes.len() as u32).to_le_bytes());
        all.extend(bytes);
    }
    let mut packed = vec![0; all.len() + (1 << 16)];
    let mut size = 0;
    // SAFETY: both buffers are ours and live through the call; the handle is closed after it.
    unsafe {
        let mut h = COMPRESSOR_HANDLE::default();
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h)?;
        let done = Compress(
            h,
            Some(all.as_ptr().cast()),
            all.len(),
            Some(packed.as_mut_ptr().cast()),
            packed.len(),
            &mut size,
        );
        let _ = CloseCompressor(h);
        done?;
    }
    packed.truncate(size);
    Ok(packed)
}

#[allow(dead_code, reason = "only the installer unpacks")]
pub fn unpack(packed: &[u8]) -> Option<Files> {
    let mut all = Vec::new();
    // SAFETY: as above. The first call only says how much room is needed.
    unsafe {
        let mut h = DECOMPRESSOR_HANDLE::default();
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h).ok()?;
        let (from, len) = (Some(packed.as_ptr().cast()), packed.len());
        let mut size = 0;
        let _ = Decompress(h, from, len, None, 0, Some(&mut size));
        all.resize(size, 0u8);
        let to = Some(all.as_mut_ptr().cast());
        let done = Decompress(h, from, len, to, size, Some(&mut size));
        let _ = CloseDecompressor(h);
        done.ok()?;
    }
    let mut rest = &all[..];
    let mut take = |n: usize| {
        let (now, after) = rest.split_at_checked(n)?;
        rest = after;
        Some(now)
    };
    let mut files = Files::new();
    while let Some(len) = take(4) {
        let name = take(u32::from_le_bytes(len.try_into().ok()?) as usize)?;
        let len = take(4)?;
        let bytes = take(u32::from_le_bytes(len.try_into().ok()?) as usize)?;
        files.push((String::from_utf8(name.to_vec()).ok()?, bytes.to_vec()));
    }
    (!files.is_empty()).then_some(files)
}
