//! Read-only review of explicit 1.5 native Pins transfers.
//!
//! Example (a synthetic Linux folder that need not exist):
//! ```json
//! {"format":"wanderer-pins-transfer","version":1,"source":"1.5.0","platform":"linux","scope":"native","pins":["/example/Projects"]}
//! ```
//! Use "windows" for exact native extended DOS references, for example
//! `"\\\\?\\C:\\Example"` in JSON. The target platform is supplied by the
//! caller, not inferred from the file or from the first path. The release,
//! platform, and scope are declarations, not verified provenance.
//!
//! The released 1.5 app has no Pins exporter. This is a separate envelope
//! for an explicitly supplied list, not a reader for WebView storage or
//! GPUI sidebar data itself. Review does not touch the filesystem,
//! determine availability, establish folder identity, or authorize opening
//! any reference. This pure parser provides no file or profile access.
//!
//! There are at most sixteen source references, each at most 4,096 UTF-16
//! units. Linux raw paths are also limited to 4,096 UTF-8 bytes. Pins with
//! display controls, noncanonical spelling, or unsupported names make
//! the whole review fail rather than being rewritten or silently skipped.

use serde::Deserialize;
use std::fmt;

const FORMAT: &str = "wanderer-pins-transfer";
const VERSION: u64 = 1;
const SOURCE: &str = "1.5.0";
/// Covers 16 × 4096 UTF-16 units even with six JSON bytes per escaped unit.
pub const MAX_EXPORT_BYTES: usize = 512 * 1024;
const MAX_PINS: usize = 16;
const MAX_PIN_UNITS: usize = 4096;
const MAX_LINUX_PATH_BYTES: usize = 4096;
const MAX_WINDOWS_COMPONENT_UNITS: usize = 255;
const MAX_WINDOWS_DEPTH: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Platform {
    Linux,
    Windows,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewError {
    TooLarge,
    InvalidDocument,
    UnsuitableFormat,
    UnsupportedVersion,
    UnsupportedRelease,
    UnsupportedPlatform,
    DifferentPlatform,
    NotNative,
    TooManyPins,
    InvalidReference { index: usize },
}

impl fmt::Display for ReviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("The Pins transfer file is too large."),
            Self::InvalidDocument => f.write_str("The Pins transfer document is invalid."),
            Self::UnsuitableFormat => f.write_str("Choose a Wanderer Pins transfer document."),
            Self::UnsupportedVersion => f.write_str("This Pins transfer version is unsupported."),
            Self::UnsupportedRelease => f.write_str("This Pins transfer release is unsupported."),
            Self::UnsupportedPlatform => f.write_str("This Pins transfer platform is unsupported."),
            Self::DifferentPlatform => f.write_str("The Pins transfer is for another platform."),
            Self::NotNative => f.write_str("Only native Pins can be reviewed."),
            Self::TooManyPins => f.write_str("A Wanderer 1.5 transfer can contain up to 16 Pins."),
            Self::InvalidReference { index } => {
                write!(
                    f,
                    "Pin {} is not a supported native folder reference.",
                    index + 1
                )
            }
        }
    }
}

impl std::error::Error for ReviewError {}

#[derive(Clone, Eq, PartialEq)]
pub struct Review {
    platform: Platform,
    paths: Vec<String>,
    duplicates: usize,
}

impl Review {
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// Exact inert reference text, in the declared source's order.
    /// Not canonicalized against a live filesystem or verified to exist.
    pub fn references(&self) -> &[String] {
        &self.paths
    }

    pub fn duplicates(&self) -> usize {
        self.duplicates
    }
}

impl fmt::Debug for Review {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not implicitly include home paths in diagnostics.
        f.debug_struct("Review")
            .field("platform", &self.platform)
            .field("references", &self.paths.len())
            .field("duplicates", &self.duplicates)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    format: String,
    version: u64,
    source: String,
    platform: String,
    scope: String,
    pins: Vec<String>,
}

/// Review the whole envelope or refuse it. Duplicates are exact string
/// matches and reduce to their first occurrence; case, Unicode spelling,
/// and Linux literal backslashes are never normalized. Even duplicates
/// must pass validation, and the 16-pin source limit is checked first.
pub fn review(bytes: &[u8], target: Platform) -> Result<Review, ReviewError> {
    use ReviewError as Error;
    if bytes.len() > MAX_EXPORT_BYTES {
        return Err(Error::TooLarge);
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| Error::InvalidDocument)?;
    if wire.format != FORMAT {
        return Err(Error::UnsuitableFormat);
    }
    if wire.version != VERSION {
        return Err(Error::UnsupportedVersion);
    }
    if wire.source != SOURCE {
        return Err(Error::UnsupportedRelease);
    }
    let platform = match wire.platform.as_str() {
        "linux" => Platform::Linux,
        "windows" => Platform::Windows,
        _ => return Err(Error::UnsupportedPlatform),
    };
    if platform != target {
        return Err(Error::DifferentPlatform);
    }
    if wire.scope != "native" {
        return Err(Error::NotNative);
    }
    if wire.pins.len() > MAX_PINS {
        return Err(Error::TooManyPins);
    }

    let mut paths = Vec::with_capacity(wire.pins.len());
    let mut duplicates = 0;
    for (index, path) in wire.pins.into_iter().enumerate() {
        if !valid_reference(&path, platform) {
            return Err(Error::InvalidReference { index });
        }
        if paths.contains(&path) {
            duplicates += 1;
        } else {
            paths.push(path);
        }
    }
    Ok(Review {
        platform,
        paths,
        duplicates,
    })
}

fn valid_reference(path: &str, platform: Platform) -> bool {
    // The released app limits saved paths by JavaScript string length, not
    // UTF-8 byte length. Refuse invisible controls/reordering rather than
    // silently changing the spelling or passing ambiguous text to a review.
    if path.is_empty()
        || path.encode_utf16().count() > MAX_PIN_UNITS
        || path.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
                )
        })
    {
        return false;
    }
    match platform {
        Platform::Linux => {
            path.len() <= MAX_LINUX_PATH_BYTES
                && path.strip_prefix('/').is_some_and(|rest| {
                    rest.is_empty() || rest.split('/').all(|part| !matches!(part, "" | "." | ".."))
                })
        }
        Platform::Windows => {
            let Some(dos) = path.strip_prefix(r"\\?\") else {
                return false;
            };
            if !matches!(dos.as_bytes(), [b'A'..=b'Z', b':', b'\\', ..]) {
                return false;
            }
            let rest = &dos[3..];
            rest.is_empty()
                || rest
                    .split('\\')
                    .enumerate()
                    .all(|(i, part)| i < MAX_WINDOWS_DEPTH && valid_windows_component(part))
        }
    }
}

fn valid_windows_component(part: &str) -> bool {
    // Match the lexical restrictions in workspace_paths_windows.rs without
    // calling its drive/volume resolver or modifying the real spelling.
    let stem = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !reserved
        && !part.chars().any(|ch| r#"\/:*?"<>|"#.contains(ch))
        && part.encode_utf16().count() <= MAX_WINDOWS_COMPONENT_UNITS
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn document(platform: &str, pins: impl Into<Value>) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "format": FORMAT, "version": VERSION, "source": SOURCE,
            "platform": platform, "scope": "native", "pins": pins.into(),
        }))
        .unwrap()
    }

    fn batch(platform: &str, paths: &[&str]) -> Vec<u8> {
        document(platform, json!(paths))
    }

    #[test]
    fn accepts_exact_ordered_inert_linux_references_and_stably_deduplicates() {
        let paths = [
            r"/Not mounted/An actual \ in a name",
            "/",
            "/Example/Café",
            "/Example/Cafe\u{301}",
            "/Example/café",
            r"/Not mounted/An actual \ in a name",
            "/",
        ];
        let reviewed = review(&batch("linux", &paths), Platform::Linux).unwrap();
        assert_eq!(reviewed.platform(), Platform::Linux);
        assert_eq!(reviewed.references(), &paths[..5]);
        assert_eq!(reviewed.duplicates(), 2);
        assert!(!format!("{reviewed:?}").contains("Not mounted"));
    }

    #[test]
    fn canonical_windows_references_are_display_only_and_do_not_case_fold_components() {
        let paths = [
            r"\\?\C:\",
            r"\\?\D:\Example\Café",
            r"\\?\D:\example\Café",
            r"\\?\D:\Example\Café",
        ];
        let reviewed = review(&batch("windows", &paths), Platform::Windows).unwrap();
        assert_eq!(reviewed.references(), &paths[..3]);
        assert_eq!(reviewed.duplicates(), 1);
        assert_eq!(reviewed.platform(), Platform::Windows);
        assert_eq!(
            review(&batch("windows", &paths), Platform::Linux),
            Err(ReviewError::DifferentPlatform)
        );
        assert_eq!(
            review(&batch("linux", &["/a"]), Platform::Windows),
            Err(ReviewError::DifferentPlatform)
        );
    }

    #[test]
    fn one_unsupported_reference_refuses_the_entire_envelope() {
        let linux = [
            "",
            "relative",
            "~/home",
            "//",
            "/a//b",
            "/a/.",
            "/a/../b",
            "/a/",
            "/nul\0",
            "/a\nline",
            "/a\u{202e}hidden",
            r"\\?\C:\test",
        ];
        for rejected in linux {
            let candidate = batch("linux", &["/known", rejected]);
            let error = review(&candidate, Platform::Linux).unwrap_err();
            assert_eq!(error, ReviewError::InvalidReference { index: 1 });
            assert!(!error.to_string().contains("/known"));
        }
        let windows = [
            r"C:\example",
            r"\\?\c:\example",
            r"\\?\C:example",
            r"\\?\C:\x\..\y",
            r"\\?\C:\x\.\y",
            r"\\?\C:\x\\y",
            r"\\?\C:\x\",
            r"\\?\C:\x/y",
            r"\\?\C:\x:stream",
            r"\\?\C:\COM¹.txt",
            r"\\?\C:\CON .txt",
            r"\\?\C:\NUL",
            r"\\?\C:\word. ",
            r"\\?\C:\word.",
            r"\\Server\Share\x",
            r"\\?\UNC\Server\Share\x",
            r"\\?\Volume{00112233-4455-6677-8899-aabbccddeeff}\x",
            r"\\.\C:\x",
            "/x",
        ];
        for rejected in windows {
            assert_eq!(
                review(
                    &batch("windows", &[r"\\?\D:\Okay", rejected]),
                    Platform::Windows
                ),
                Err(ReviewError::InvalidReference { index: 1 }),
                "{rejected:?}",
            );
        }
    }

    #[test]
    fn exact_boundaries_reject_without_slicing_or_discarding() {
        let accepted = format!("/a/{}", "é".repeat(2046));
        let accepted = format!("{accepted}b");
        let rejected = format!("{accepted}b");
        assert_eq!(accepted.len(), MAX_LINUX_PATH_BYTES);
        assert!(review(&batch("linux", &[&accepted]), Platform::Linux).is_ok());
        assert_eq!(
            review(&batch("linux", &[&rejected]), Platform::Linux),
            Err(ReviewError::InvalidReference { index: 0 })
        );

        let good_segment = format!("{}a", "😀".repeat(127));
        let bad_segment = format!("{good_segment}b");
        let accepted = format!(r"\\?\C:\{good_segment}");
        let rejected = format!(r"\\?\C:\{bad_segment}");
        assert!(review(&batch("windows", &[&accepted]), Platform::Windows).is_ok());
        assert_eq!(
            review(&batch("windows", &[&rejected]), Platform::Windows),
            Err(ReviewError::InvalidReference { index: 0 })
        );
        let base = format!(
            r"\\?\C:\{}{}",
            (0..16)
                .map(|_| format!("{}\\", "a".repeat(250)))
                .collect::<String>(),
            "b".repeat(73)
        );
        assert_eq!(base.encode_utf16().count(), MAX_PIN_UNITS);
        assert!(review(&batch("windows", &[&base]), Platform::Windows).is_ok());
        assert_eq!(
            review(&batch("windows", &[&format!("{base}b")]), Platform::Windows),
            Err(ReviewError::InvalidReference { index: 0 })
        );
        let deep = format!("{}{}", r"\\?\D:\", vec!["a"; MAX_WINDOWS_DEPTH].join("\\"));
        assert!(review(&batch("windows", &[&deep]), Platform::Windows).is_ok());
        assert_eq!(
            review(
                &batch("windows", &[&format!(r"{deep}\c")]),
                Platform::Windows
            ),
            Err(ReviewError::InvalidReference { index: 0 })
        );

        let repeated = ["/repeat"; MAX_PINS + 1];
        assert_eq!(
            review(&batch("linux", &repeated), Platform::Linux),
            Err(ReviewError::TooManyPins)
        );
        let full = review(&batch("linux", &repeated[..MAX_PINS]), Platform::Linux).unwrap();
        assert_eq!(full.references(), &["/repeat"]);
        assert_eq!(full.duplicates(), MAX_PINS - 1);

        let mut bytes = batch("linux", &[]);
        bytes.resize(MAX_EXPORT_BYTES, b' ');
        assert!(
            review(&bytes, Platform::Linux)
                .unwrap()
                .references()
                .is_empty()
        );
        bytes.push(b' ');
        assert_eq!(review(&bytes, Platform::Linux), Err(ReviewError::TooLarge));
    }

    #[test]
    fn refuses_raw_or_ambiguous_documents_and_distinguishes_envelope_errors() {
        const VALID: &str = r#"{"format":"wanderer-pins-transfer","version":1,"source":"1.5.0","platform":"linux","scope":"native","pins":["/folder"]}"#;
        let check = |raw: &str| review(raw.as_bytes(), Platform::Linux);
        assert!(check(VALID).is_ok());
        for raw in [
            r#"["/folder"]"#.to_owned(),
            VALID.replace(
                r#""scope":"native""#,
                r#""scope":"native","destination":"/outside""#,
            ),
            VALID.replace(
                r#""pins":["/folder"]"#,
                r#""pins":[],"pi\u006es":["/folder"]"#,
            ),
            VALID.replace(r#""pins":["/folder"]"#, r#""pins":["/folder",null]"#),
            VALID.replace("/folder", r"/bad/\ud800"),
            format!("{VALID} true"),
        ] {
            assert_eq!(check(&raw), Err(ReviewError::InvalidDocument));
        }
        for (old, new, expected) in [
            (FORMAT, "other-transfer", ReviewError::UnsuitableFormat),
            (
                "\"version\":1",
                "\"version\":2",
                ReviewError::UnsupportedVersion,
            ),
            (SOURCE, "1.4.0", ReviewError::UnsupportedRelease),
            ("linux", "posix", ReviewError::UnsupportedPlatform),
            ("native", "sample", ReviewError::NotNative),
        ] {
            assert_eq!(check(&VALID.replace(old, new)), Err(expected));
        }
        assert_eq!(
            review(b"\xff", Platform::Linux),
            Err(ReviewError::InvalidDocument)
        );
    }
}
