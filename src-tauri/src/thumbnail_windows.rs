//! Prefer a file glyph to decoding anything except bounded PNG/JPEG images.
//! Pixels leave the backend in a fresh thumbnail PNG without source metadata.

use crate::image_preview_windows::{CheckedImage, checked_image, encode_base64};
use std::{
    path::Path,
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};
use windows::Win32::{
    Graphics::Imaging::{
        CLSID_WICImagingFactory, CLSID_WICJpegDecoder, CLSID_WICPngDecoder,
        GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder, IWICImagingFactory, IWICPalette,
        WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    },
    System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
};

const THUMBNAIL_EDGE: u32 = 96;
const DETAIL_EDGE: u32 = 640;
const MAX_THUMBNAIL_BYTES: usize = 64 * 1024;
const MAX_DETAIL_BYTES: usize = 2 * 1024 * 1024;
const MAX_JOBS: usize = 2;
static ACTIVE_JOBS: AtomicUsize = AtomicUsize::new(0);

// Acquire before spawning so requests from any window share a hard job limit.
pub(crate) struct Job(());

impl Job {
    pub(crate) fn try_start() -> Option<Self> {
        ACTIVE_JOBS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
            (count < MAX_JOBS).then_some(count + 1)
        }).ok().map(|_| Self(()))
    }

    pub(crate) fn run(self, path: &Path, detail: bool, tag: Option<&crate::tag_identity_windows::TagIdentity>) -> Option<String> {
        let (edge, max_bytes) = if detail { (DETAIL_EDGE, MAX_DETAIL_BYTES) }
            else { (THUMBNAIL_EDGE, MAX_THUMBNAIL_BYTES) };
        let image = checked_image(path, tag).ok()??;
        let (width, height, pixels) = decode_pixels(&image, edge).ok()?;
        let orientation = if image.mime == "image/jpeg" { jpeg_orientation(&image.bytes) } else { None };
        let (width, height, pixels) = orient_pixels(width, height, pixels, orientation.unwrap_or(1));
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
        writer.finish().ok()?;
        if png.len() > max_bytes { return None; }
        Some(format!("data:image/png;base64,{}", encode_base64(&png)))
    }
}

impl Drop for Job {
    fn drop(&mut self) { ACTIVE_JOBS.fetch_sub(1, Ordering::Relaxed); }
}

// Each call stays on one blocking worker until all COM interfaces are released.
struct ComApartment;

impl ComApartment {
    fn init() -> windows::core::Result<Self> {
        // Balance every successful HRESULT, including S_FALSE.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()?; }
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}

// Only look at the inline Orientation short in IFD0 of the first Exif
// APP1 segment. Don't traverse subdirectories, follow value pointers, or
// propagate metadata to the new PNG.
fn tiff_orientation(bytes: &[u8]) -> Option<u16> {
    let little_endian = match bytes.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |offset: usize| -> Option<u16> {
        let raw = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
        Some(if little_endian { u16::from_le_bytes(raw) } else { u16::from_be_bytes(raw) })
    };
    let u32_at = |offset: usize| -> Option<u32> {
        let raw = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
        Some(if little_endian { u32::from_le_bytes(raw) } else { u32::from_be_bytes(raw) })
    };
    if u16_at(2)? != 42 { return None; }
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    if ifd < 8 { return None; }
    let count = usize::from(u16_at(ifd)?);
    let start = ifd.checked_add(2)?;
    let end = start.checked_add(count * 12)?;
    bytes.get(start..end)?;
    for offset in (start..end).step_by(12) {
        if u16_at(offset)? == 274 && u16_at(offset + 2)? == 3 && u32_at(offset + 4)? == 1 {
            let orientation = u16_at(offset + 8)?;
            return (1..=8).contains(&orientation).then_some(orientation);
        }
    }
    None
}

fn jpeg_orientation(bytes: &[u8]) -> Option<u16> {
    let mut at = bytes.strip_prefix(&[0xff, 0xd8])?;
    while !at.is_empty() {
        at = at.strip_prefix(&[0xff])?;
        while let Some(rest) = at.strip_prefix(&[0xff]) { at = rest; }
        let (&marker, rest) = at.split_first()?;
        if matches!(marker, 0x00 | 0xd9 | 0xda) { return None; }
        if matches!(marker, 0x01 | 0xd0..=0xd7) { at = rest; continue; }
        let length = usize::from(u16::from_be_bytes(rest.get(..2)?.try_into().ok()?));
        if marker == 0xe1 {
            if let Some(tiff) = rest.get(2..length)?.strip_prefix(b"Exif\0\0") {
                return tiff_orientation(tiff);
            }
        }
        if length < 2 { return None; }
        at = rest.get(length..)?;
    }
    None
}

// Only the bounded thumbnail is transformed; all coordinates below refer
// to a raster of at most DETAIL_EDGE squared pixels.
fn orient_pixels(width: u32, height: u32, pixels: Vec<u8>, orientation: u16) -> (u32, u32, Vec<u8>) {
    if !(2..=8).contains(&orientation) { return (width, height, pixels); }
    let (out_width, out_height) = if orientation >= 5 { (height, width) } else { (width, height) };
    let mut output = vec![0; pixels.len()];
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = match orientation {
                2 => (width - 1 - x, y),
                3 => (width - 1 - x, height - 1 - y),
                4 => (x, height - 1 - y),
                5 => (y, x),
                6 => (height - 1 - y, x),
                7 => (height - 1 - y, width - 1 - x),
                8 => (y, width - 1 - x),
                _ => (x, y),
            };
            let from = ((y * width + x) * 4) as usize;
            let to = ((dy * out_width + dx) * 4) as usize;
            output[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
        }
    }
    (out_width, out_height, output)
}

fn scaled_dimensions(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= edge { return (width, height); }
    let fit = |extent: u32| ((extent * edge + longest / 2) / longest).max(1);
    (fit(width), fit(height))
}

fn decode_pixels(image: &CheckedImage, edge: u32) -> Result<(u32, u32, Vec<u8>), ()> {
    let _com = ComApartment::init().map_err(|_| ())?;
    // Select the known Microsoft raster decoder instead of enumerating codecs
    // or letting a path, registry thumbnail provider, or file choose the codec.
    let class = match image.mime {
        "image/png" => &CLSID_WICPngDecoder,
        "image/jpeg" => &CLSID_WICJpegDecoder,
        _ => return Err(()),
    };
    // WIC borrows the in-memory image until the stream and all of its consumers
    // are dropped here. No interface escapes, no metadata query, and no path I/O.
    let (width, height, mut pixels) = unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|_| ())?;
        let stream = factory.CreateStream().map_err(|_| ())?;
        stream.InitializeFromMemory(&image.bytes).map_err(|_| ())?;
        let decoder: IWICBitmapDecoder =
            CoCreateInstance(class, None, CLSCTX_INPROC_SERVER).map_err(|_| ())?;
        decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand).map_err(|_| ())?;
        if decoder.GetFrameCount().map_err(|_| ())? != 1 { return Err(()); }
        let frame = decoder.GetFrame(0).map_err(|_| ())?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height).map_err(|_| ())?;
        if (width, height) != (image.width, image.height) { return Err(()); }
        let (width, height) = scaled_dimensions(width, height, edge);
        let source = factory.CreateFormatConverter().map_err(|_| ())?;
        source.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
            None::<&IWICPalette>, 0.0, WICBitmapPaletteTypeCustom).map_err(|_| ())?;
        let stride = width * 4;
        let mut pixels = vec![0; (stride * height) as usize];
        if (width, height) != (image.width, image.height) {
            let scaler = factory.CreateBitmapScaler().map_err(|_| ())?;
            scaler.Initialize(&source, width, height, WICBitmapInterpolationModeFant).map_err(|_| ())?;
            if scaler.GetPixelFormat().map_err(|_| ())? != GUID_WICPixelFormat32bppPBGRA { return Err(()); }
            scaler.CopyPixels(ptr::null(), stride, &mut pixels).map_err(|_| ())?;
        } else {
            source.CopyPixels(ptr::null(), stride, &mut pixels).map_err(|_| ())?;
        }
        (width, height, pixels)
    };
    // Area scaling uses premultiplied alpha; PNG stores straight RGBA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        let alpha = u32::from(pixel[3]);
        for value in &mut pixel[..3] {
            *value = if alpha == 0 { 0 } else {
                ((u32::from(*value) * 255 + alpha / 2) / alpha).min(255) as u8
            };
        }
    }
    Ok((width, height, pixels))
}
