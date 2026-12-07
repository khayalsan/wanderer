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
const MAX_THUMBNAIL_BYTES: usize = 64 * 1024;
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

    pub(crate) fn run(self, path: &Path) -> Option<String> {
        let image = checked_image(path).ok()??;
        let (width, height, pixels) = decode_pixels(&image).ok()?;
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
        writer.finish().ok()?;
        if png.len() > MAX_THUMBNAIL_BYTES { return None; }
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

fn scaled_dimensions(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= THUMBNAIL_EDGE { return (width, height); }
    let fit = |extent: u32| ((extent * THUMBNAIL_EDGE + longest / 2) / longest).max(1);
    (fit(width), fit(height))
}

fn decode_pixels(image: &CheckedImage) -> Result<(u32, u32, Vec<u8>), ()> {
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
        let (width, height) = scaled_dimensions(width, height);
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
