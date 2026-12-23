//! File-kind glyphs from the 1.5 workspace. Classification is display-only:
//! it never opens, parses, or grants an action on a file.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Folder,
    Link,
    File,
    Image,
    Video,
    Audio,
    Pdf,
    Code,
    Archive,
}

fn classify(kind: Kind, name: &str) -> Glyph {
    match kind {
        Kind::Folder => return Glyph::Folder,
        Kind::Link => return Glyph::Link,
        Kind::File => {}
    }
    let ext = name.rsplit_once('.').map(|(_, ext)| ext);
    let matches = |list: &[&str]| {
        ext.is_some_and(|ext| list.iter().any(|item| item.eq_ignore_ascii_case(ext)))
    };
    match () {
        _ if matches(&["png", "jpg", "jpeg", "gif", "webp", "svg"]) => Glyph::Image,
        _ if matches(&[
            "mp4", "mov", "mkv", "webm", "avi", "m4v", "mpeg", "mpg", "wmv", "ogv",
        ]) =>
        {
            Glyph::Video
        }
        _ if matches(&[
            "mp3", "wav", "aac", "m4a", "flac", "ogg", "opus", "wma", "aiff", "oga",
        ]) =>
        {
            Glyph::Audio
        }
        _ if matches(&["pdf"]) => Glyph::Pdf,
        _ if matches(&["md", "txt", "csv", "json", "ts", "tsx", "rs", "html", "css"]) => {
            Glyph::Code
        }
        _ if matches(&["zip", "tar", "gz"]) => Glyph::Archive,
        _ => Glyph::File,
    }
}

macro_rules! icon {
    ($body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
        .as_bytes()
    };
}

const IMAGE_ICON: &[u8] = icon!(
    r#"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m4 17 5-5 3 3 3-4 6 7"/>"#
);

// Match the 1.5 file-pane glyphs. The generic icons in main.rs also serve
// other surfaces, so keep this adjustment local to list and grid entries.
const FOLDER_ICON: &[u8] = icon!(
    r#"<path d="M2.5 7.5A2.5 2.5 0 0 1 5 5h4.1l2.1 2H19a2.5 2.5 0 0 1 2.5 2.5v9A2.5 2.5 0 0 1 19 21H5a2.5 2.5 0 0 1-2.5-2.5z"/>"#
);
const FILE_ICON: &[u8] = icon!(
    r#"<path d="M6 2.5h7l5 5V21H6a2 2 0 0 1-2-2V4.5a2 2 0 0 1 2-2Z"/><path d="M13 2.5V8h5"/>"#
);
const LINK_ICON: &[u8] = icon!(
    r#"<path d="M10 13a5 5 0 0 0 7.1 0l2-2A5 5 0 0 0 12 4l-1.3 1.3M14 11a5 5 0 0 0-7.1 0l-2 2A5 5 0 0 0 12 20l1.3-1.3"/>"#
);

#[cfg(target_os = "linux")]
pub(super) fn paint_image_fallback(window: &mut Window, cx: &App, bounds: gpui::Bounds<gpui::Pixels>) {
    let color = rgb(workspace_palette::get(cx).image).into();
    let _ = window.paint_svg(bounds, "wanderer-grid-photo-symbol".into(), Some(IMAGE_ICON), Default::default(), color, cx);
}

pub(super) fn entry(cx: &App, kind: Kind, name: &str, width: f32) -> gpui::Svg {
    let palette = workspace_palette::get(cx);
    let (data, color) = match classify(kind, name) {
        Glyph::Folder => (FOLDER_ICON, palette.folder),
        Glyph::Link => (LINK_ICON, palette.muted),
        Glyph::File => (FILE_ICON, palette.muted),
        Glyph::Image => (
            IMAGE_ICON,
            palette.image,
        ),
        Glyph::Video => (
            icon!(
                r#"<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="m10 8.5 5.5 3.5-5.5 3.5z"/>"#
            ),
            palette.image,
        ),
        Glyph::Audio => (
            icon!(
                r#"<path d="M9 17V5.5L20 3v11.5"/><ellipse cx="6" cy="17.5" rx="3" ry="2.5"/><ellipse cx="17" cy="15" rx="3" ry="2.5"/>"#
            ),
            palette.image,
        ),
        Glyph::Pdf => (
            icon!(
                r#"<path d="M6 2.5h7l5 5V21H6a2 2 0 0 1-2-2V4.5a2 2 0 0 1 2-2Z"/><path d="M13 2.5V8h5M7 16h8"/>"#
            ),
            palette.pdf,
        ),
        Glyph::Code => (
            icon!(r#"<path d="m8 7-5 5 5 5m8-10 5 5-5 5M14 4l-4 16"/>"#),
            palette.code,
        ),
        Glyph::Archive => (
            icon!(
                r#"<rect x="4" y="3" width="16" height="18" rx="2"/><path d="M4 9h16M11 3v6m2 3h-2v4h2z"/>"#
            ),
            palette.archive,
        ),
    };
    svg()
        .data(data)
        .size(px(width))
        .flex_shrink_0()
        .text_color(rgb(color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_real_node_kind_and_only_uses_file_name_for_the_glyph() {
        assert_eq!(classify(Kind::Folder, "not-a-file.jpg"), Glyph::Folder);
        assert_eq!(classify(Kind::Link, "linked.pdf"), Glyph::Link);
        for (name, expected) in [
            ("file.JPEG", Glyph::Image),
            ("footage.OGV", Glyph::Video),
            ("sample.OGA", Glyph::Audio),
            ("report.PDF", Glyph::Pdf),
            ("notes.TXT", Glyph::Code),
            ("src.TAR.GZ", Glyph::Archive),
            ("pdf", Glyph::File),
            ("name.", Glyph::File),
            ("file.docx", Glyph::File),
        ] {
            assert_eq!(classify(Kind::File, name), expected);
        }
    }
}
