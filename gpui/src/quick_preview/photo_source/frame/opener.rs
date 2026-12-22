//! Read-only bridge from a checked ordinary photo opener. A normal preview
//! keeps its existing fallback, and only the exact decoder result can carry
//! crop provenance. No editing or publication API is exported here.
use super::{
    super::read_preview_with_receipt, Admission, BoundFrame, SourceReceipt, checkpoint,
    decode_image,
};
use crate::{
    image_preview,
    navigation::Row,
    quick_preview::{Data, browse, neighbor_eligible},
};
use gpui::{Image, RenderImage, SvgRenderer};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// The library keeps receipt construction and future crop operations sealed.
/// The app can only borrow the exact frame for painting.
pub struct CheckedCropFrame(BoundFrame);

impl CheckedCropFrame {
    pub fn image(&self) -> &Arc<RenderImage> {
        self.0.frame()
    }
}

pub enum OpenerPhoto {
    Ordinary(Data),
    /// Defensive fallback when the fixed decoder did not prove the low crop
    /// geometry. Ordinary assets can still consume the very same input.
    OrdinaryImage(Arc<Image>),
    /// Bounded direct preview, but its receipt was stale after decode.
    Direct(Arc<RenderImage>),
    Checked(CheckedCropFrame),
}

/// Reuse the checked row reader. This is only for the Home-backed popup
/// opener, not stepped neighbors. Even a downgraded fallback is bound to the
/// original normal one-read result, never another open for image contents.
pub fn read_opener_photo(
    home: &Path,
    row: &Row,
    renderer: SvgRenderer,
    cancel: &AtomicBool,
) -> Result<OpenerPhoto, String> {
    checkpoint(cancel)?;
    if !neighbor_eligible(row) {
        return Ok(OpenerPhoto::Ordinary(Data::Unsupported));
    }
    let Some(format) = image_preview::format(&row.path) else {
        return browse::read_neighbor(row).map(OpenerPhoto::Ordinary);
    };
    browse::read_checked(row, |path, held| {
        checkpoint(cancel)?;
        let (data, receipt) = read_preview_with_receipt(home, path, held)?;
        finish_open(data, receipt, format, renderer, cancel)
    })
}

fn finish_open(
    data: Data,
    receipt: Option<SourceReceipt>,
    format: image_preview::Format,
    renderer: SvgRenderer,
    cancel: &AtomicBool,
) -> Result<OpenerPhoto, String> {
    checkpoint(cancel)?;
    let Some(receipt) = receipt else {
        return Ok(OpenerPhoto::Ordinary(data));
    };
    let admission = Admission::check(&data, format, cancel);
    checkpoint(cancel)?;
    let Ok(admission) = admission else {
        return Ok(OpenerPhoto::Ordinary(data));
    };
    let Data::Raster { bytes, .. } = data else {
        return Ok(OpenerPhoto::Ordinary(data));
    };
    let source = Image::from_bytes(admission.format, bytes);
    let frame = decode_image(&source, renderer, cancel)?;
    if !admission.accepts(&frame) {
        return Ok(OpenerPhoto::OrdinaryImage(Arc::new(source)));
    }
    let current = receipt.revalidate().is_ok();
    checkpoint(cancel)?;
    if current {
        Ok(OpenerPhoto::Checked(CheckedCropFrame(BoundFrame {
            receipt,
            frame,
        })))
    } else {
        Ok(OpenerPhoto::Direct(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::UNIX_EPOCH};

    #[test]
    fn cancelled_or_replaced_after_the_held_read_cannot_commit_an_opener() {
        let root = tempfile::tempdir().unwrap();
        let photo = root.path().join("Synthetic.png");
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut output = encoder.write_header().unwrap();
            output.write_image_data(&[13, 21, 34, 255]).unwrap();
            output.finish().unwrap();
        }
        fs::write(&photo, &png).unwrap();
        let metadata = fs::metadata(&photo).unwrap();
        let row = Row {
            path: photo.clone(),
            name: "Synthetic.png".into(),
            kind: crate::navigation::Kind::File,
            size: Some(metadata.len()),
            modified: Some(
                metadata
                    .modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        };
        for replaced in [false, true] {
            let cancel = AtomicBool::new(false);
            crate::quick_preview::RASTER_READS.with(|reads| reads.set(0));
            let result = browse::read_checked(&row, |path, held| {
                let (data, receipt) = read_preview_with_receipt(root.path(), path, held)?;
                assert!(receipt.is_some());
                if replaced {
                    fs::rename(path, root.path().join("Moved.png")).unwrap();
                    fs::write(path, &png).unwrap();
                } else {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                finish_open(
                    data,
                    receipt,
                    image_preview::format(path).unwrap(),
                    SvgRenderer::new(Arc::new(())),
                    &cancel,
                )
            });
            crate::quick_preview::RASTER_READS.with(|reads| assert_eq!(reads.get(), 1));
            if replaced {
                // The outer ordinary held/visible identity check must win
                // over any otherwise usable but stale direct render result.
                assert!(matches!(result, Err(message) if message == browse::CHANGED));
            } else {
                assert!(matches!(result, Err(message) if message == super::super::STOPPED));
            }
        }
        assert_eq!(fs::read(photo).unwrap(), png);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }
}
