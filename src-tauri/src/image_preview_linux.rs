//! Read a bounded raster from a checked regular file beneath Home.
use crate::{editor_save_as::{open_beneath, open_home}, filesystem, image_preview};
use std::{io::Read, os::unix::fs::MetadataExt, path::{Component, Path}};

fn checked_image(path: &Path) -> Result<Option<image_preview::CheckedImage>, String> {
    let Some(format) = image_preview::format(path) else { return Ok(None); };
    let root = filesystem::home()?;
    let relative = path.strip_prefix(&root).map_err(|_| "Image must be inside Home")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Invalid image path".into());
    }
    let home = open_home(&root)?;
    let mut file = open_beneath(&home, relative,
        libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW, 0)?;
    let before = file.metadata().map_err(|_| "Image is unavailable")?;
    if !before.is_file() || before.nlink() != 1 {
        return Err("Choose a regular, unlinked image".into());
    }
    if before.len() > image_preview::MAX_BYTES {
        return Err("This image is too large to preview".into());
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&mut file).take(image_preview::MAX_BYTES + 1).read_to_end(&mut bytes)
        .map_err(|_| "This image could not be read")?;
    let after = file.metadata().map_err(|_| "Image is unavailable")?;
    if bytes.len() as u64 != before.len() || after.len() != before.len()
        || after.mtime() != before.mtime() || after.mtime_nsec() != before.mtime_nsec()
        || after.ctime() != before.ctime() || after.ctime_nsec() != before.ctime_nsec() {
        return Err("The image changed while reading it".into());
    }
    image_preview::inspect(bytes, format).map(Some)
}

pub(crate) fn preview(path: &Path) -> Result<Option<String>, String> {
    Ok(checked_image(path)?.map(image_preview::CheckedImage::into_data_url))
}

use gdk_pixbuf::{PixbufLoader, prelude::PixbufLoaderExt};
use std::sync::atomic::{AtomicUsize, Ordering};

static JOBS: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct ThumbnailJob;

impl ThumbnailJob {
    pub(crate) fn try_start() -> Option<Self> {
        JOBS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count|
            (count < 2).then_some(count + 1)).ok()?;
        Some(Self)
    }

    pub(crate) fn run(self, path: &Path, detail: bool) -> Option<String> {
        let checked = checked_image(path).ok()??;
        let edge = if detail { 640 } else { 96 };
        let loader = PixbufLoader::with_mime_type(checked.mime).ok()?;
        let _size_handler = loader.connect_size_prepared(move |loader, width, height| {
            let longest = width.max(height);
            if width > 0 && height > 0 && longest > edge {
                let fit = |side| ((i64::from(side) * i64::from(edge)) / i64::from(longest)).max(1) as i32;
                loader.set_size(fit(width), fit(height));
            }
        });
        let wrote = loader.write(&checked.bytes);
        let closed = loader.close();
        wrote.ok()?;
        closed.ok()?;
        let pixbuf = loader.pixbuf()?;
        let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
        if pixbuf.width().max(pixbuf.height()) > edge { return None; }
        let png = pixbuf.save_to_bufferv("png", &[]).ok()?;
        if png.len() > if detail { 2 * 1024 * 1024 } else { 64 * 1024 } { return None; }
        Some(format!("data:image/png;base64,{}", image_preview::encode_base64(&png)))
    }
}

impl Drop for ThumbnailJob {
    fn drop(&mut self) { JOBS.fetch_sub(1, Ordering::Relaxed); }
}
