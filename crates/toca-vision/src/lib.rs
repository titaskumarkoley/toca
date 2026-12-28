//! Frame encoding for models and for `toca shot`.
#![forbid(unsafe_code)]

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{PixelType, ResizeAlg, ResizeOptions, Resizer};
use toca_core::{Error, Frame, Point, Result};

/// A frame prepared for a model, with what it takes to map model coordinates back.
#[derive(Debug, Clone)]
pub struct EncodedImage {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Physical pixels per image pixel (≥ 1.0).
    pub scale: f64,
    /// Top-left of the monitor on the virtual desktop.
    pub origin: Point,
    /// The model points at this picture in thousandths of its size instead of pixels.
    pub thousandths: bool,
}

impl EncodedImage {
    /// Maps a point the model gave to physical virtual-desktop pixels, clamped to the image.
    pub fn to_desktop(&self, p: Point) -> Point {
        let along = |v: i32, size: u32| -> f64 {
            let last = f64::from(size.max(1) - 1);
            let v = if self.thousandths {
                f64::from(v) * f64::from(size) / 1000.0
            } else {
                f64::from(v)
            };
            v.clamp(0.0, last) * self.scale
        };
        let x = along(p.x, self.width).round() as i32;
        let y = along(p.y, self.height).round() as i32;
        Point::new(self.origin.x + x, self.origin.y + y)
    }
}

/// Size that fits `long_edge` on the longer side, keeping the aspect ratio. Never upscales.
pub fn fit(width: u32, height: u32, long_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= long_edge {
        return (width, height);
    }
    let s = long_edge as f64 / longest as f64;
    (
        ((width as f64 * s).round() as u32).max(1),
        ((height as f64 * s).round() as u32).max(1),
    )
}

/// Returns a copy of `frame` with every desktop rectangle in `masks` painted solid dark slate
/// so password/secret fields never leave the machine inside model screenshots.
pub fn mask_rects<'a>(frame: &'a Frame, masks: &[toca_core::Rect]) -> std::borrow::Cow<'a, Frame> {
    if masks.is_empty() {
        return std::borrow::Cow::Borrowed(frame);
    }
    let ox = frame.monitor.bounds.x;
    let oy = frame.monitor.bounds.y;
    let fw = frame.width as i32;
    let fh = frame.height as i32;
    // The overview of all monitors is captured smaller than the desktop it shows.
    let scale = |px: i32, frame: i32, desktop: i32, up: bool| -> i32 {
        if desktop <= 0 || frame == desktop {
            return px;
        }
        let v = px as f64 * frame as f64 / desktop as f64;
        (if up { v.ceil() } else { v.floor() }) as i32
    };
    let (dw, dh) = (frame.monitor.bounds.w, frame.monitor.bounds.h);
    let mut clipped = Vec::new();
    for r in masks {
        let x0 = scale(r.x - ox, fw, dw, false).clamp(0, fw);
        let y0 = scale(r.y - oy, fh, dh, false).clamp(0, fh);
        let x1 = scale(r.x + r.w - ox, fw, dw, true).clamp(0, fw);
        let y1 = scale(r.y + r.h - oy, fh, dh, true).clamp(0, fh);
        if x1 > x0 && y1 > y0 {
            clipped.push((x0 as usize, y0 as usize, x1 as usize, y1 as usize));
        }
    }
    if clipped.is_empty() {
        return std::borrow::Cow::Borrowed(frame);
    }
    let mut data = frame.data.to_vec();
    let row = frame.width as usize * 4;
    for (x0, y0, x1, y1) in clipped {
        for y in y0..y1 {
            let off = y * row;
            for x in x0..x1 {
                let p = off + x * 4;
                // BGRA solid dark mask (#0c0f16).
                data[p] = 22;
                data[p + 1] = 15;
                data[p + 2] = 12;
                data[p + 3] = 255;
            }
        }
    }
    std::borrow::Cow::Owned(Frame {
        data: std::sync::Arc::from(data),
        ..frame.clone()
    })
}

/// Rows in a JPEG block row: a band ends at a multiple of this. From quality 90 on, colour is
/// kept at full resolution and the blocks are smaller.
fn block(quality: u8) -> u32 {
    if quality < 90 { 16 } else { 8 }
}

/// Rows below which another thread costs more than it saves.
const MIN_BAND: u32 = 96;
const MAX_BANDS: u32 = 8;

/// Downscales a BGRA frame so its long edge is at most `long_edge`, then JPEG-encodes it.
///
/// Both are done in horizontal bands, one thread each, and the bands are joined with JPEG
/// restart markers, so the result is one ordinary baseline picture.
pub fn encode_for_model(frame: &Frame, long_edge: u32, quality: u8) -> Result<EncodedImage> {
    let (w, h) = fit(frame.width, frame.height, long_edge);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let bands = threads.min(MAX_BANDS).min(h / MIN_BAND).max(1);
    Ok(EncodedImage {
        jpeg: jpeg_in_bands(frame, (w, h), quality, bands)?,
        width: w,
        height: h,
        scale: frame.width as f64 / w as f64,
        origin: Point::new(frame.monitor.bounds.x, frame.monitor.bounds.y),
        thousandths: false,
    })
}

fn jpeg_in_bands(frame: &Frame, size: (u32, u32), quality: u8, bands: u32) -> Result<Vec<u8>> {
    let (w, h) = size;
    let block = block(quality);
    if bands <= 1 || h <= block {
        return jpeg_band(frame, size, 0..h, quality, 0);
    }
    let rows = h.div_ceil(block).div_ceil(bands) * block;
    let blocks = w.div_ceil(block) * (rows / block);
    let Ok(interval) = u16::try_from(blocks) else {
        return jpeg_band(frame, size, 0..h, quality, 0);
    };
    let parts: Vec<Result<Vec<u8>>> = std::thread::scope(|s| {
        let work: Vec<_> = (0..h)
            .step_by(rows as usize)
            .map(|y| {
                let band = y..(y + rows).min(h);
                s.spawn(move || jpeg_band(frame, size, band, quality, interval))
            })
            .collect();
        work.into_iter()
            .map(|t| {
                t.join()
                    .unwrap_or_else(|_| Err(Error::Other("jpeg: a band failed".into())))
            })
            .collect()
    });
    join_bands(parts.into_iter().collect::<Result<Vec<_>>>()?, h)
        .ok_or_else(|| Error::Other("jpeg: the bands do not fit together".into()))
}

/// The rows `band` of the frame scaled to `size`, as a JPEG of their own.
fn jpeg_band(
    frame: &Frame,
    size: (u32, u32),
    band: std::ops::Range<u32>,
    quality: u8,
    restart_interval: u16,
) -> Result<Vec<u8>> {
    let (w, h) = size;
    let rows = band.end - band.start;
    let row = frame.width as usize * 4;
    let pixels: std::borrow::Cow<'_, [u8]> = if size == (frame.width, frame.height) {
        std::borrow::Cow::Borrowed(&frame.data[band.start as usize * row..band.end as usize * row])
    } else {
        let src = ImageRef::new(frame.width, frame.height, &frame.data, PixelType::U8x4)
            .map_err(|e| Error::Other(format!("resize source: {e}")))?;
        let mut dst = Image::new(w, rows, PixelType::U8x4);
        let per_row = f64::from(frame.height) / f64::from(h);
        let top = f64::from(band.start) * per_row;
        let tall = (f64::from(rows) * per_row).min(f64::from(frame.height) - top);
        // Desktop alpha is not meaningful: resize the four channels independently.
        let opts = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(fast_image_resize::FilterType::Box))
            .crop(0.0, top, f64::from(frame.width), tall)
            .use_alpha(false);
        Resizer::new()
            .resize(&src, &mut dst, &opts)
            .map_err(|e| Error::Other(format!("resize: {e}")))?;
        std::borrow::Cow::Owned(dst.into_vec())
    };

    let too_big = |_| Error::Other("jpeg: the picture is too large".into());
    let mut jpeg = Vec::with_capacity((w * rows / 4) as usize);
    let mut enc = jpeg_encoder::Encoder::new(&mut jpeg, quality);
    enc.set_sampling_factor(match block(quality) {
        8 => jpeg_encoder::SamplingFactor::F_1_1,
        _ => jpeg_encoder::SamplingFactor::F_2_2,
    });
    enc.set_restart_interval(restart_interval);
    enc.encode(
        &pixels,
        u16::try_from(w).map_err(too_big)?,
        u16::try_from(rows).map_err(too_big)?,
        jpeg_encoder::ColorType::Bgra,
    )
    .map_err(|e| Error::Other(format!("jpeg: {e}")))?;
    Ok(jpeg)
}

/// One picture `height` rows tall from JPEGs of its bands. They share their tables, so the
/// first one's header does for all, with a restart marker between the scans.
fn join_bands(parts: Vec<Vec<u8>>, height: u32) -> Option<Vec<u8>> {
    let mut parts = parts.into_iter();
    let mut out = parts.next()?;
    let (frame_header, _) = segments(&out)?;
    let height = u16::try_from(height).ok()?.to_be_bytes();
    // Marker, length and sample precision come before the height.
    out.get_mut(frame_header + 5..frame_header + 7)?
        .copy_from_slice(&height);
    for (i, part) in parts.enumerate() {
        out.truncate(out.len() - END.len());
        out.extend_from_slice(&[0xff, 0xd0 + (i % 8) as u8]);
        let (_, scan) = segments(&part)?;
        out.extend_from_slice(part.get(scan..)?);
    }
    out.ends_with(&END).then_some(out)
}

const END: [u8; 2] = [0xff, 0xd9];

/// Where the frame header (its marker) and the scan data of a baseline JPEG start.
fn segments(jpeg: &[u8]) -> Option<(usize, usize)> {
    let (mut at, mut frame_header) = (2, None);
    loop {
        let &[0xff, marker, hi, lo] = jpeg.get(at..at + 4)? else {
            return None;
        };
        let next = at + 2 + usize::from(u16::from_be_bytes([hi, lo]));
        match marker {
            0xc0 => frame_header = Some(at),
            0xda => return Some((frame_header?, next)),
            _ => {}
        }
        at = next;
    }
}
