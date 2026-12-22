//! Pure codec for a deliberately narrow Linux local-file URI subset.
//! It never accesses a clipboard or filesystem. Decoded rows are display
//! text, not checked paths, file identities, or transfer authority.
use std::collections::HashSet;

const MAX_PAYLOAD_BYTES: usize = 1024 * 1024;
const MAX_RECORDS: usize = 1024;
const MAX_PATH_BYTES: usize = 4096;
const MAX_URI_BYTES: usize = "file://localhost".len() + 3 * MAX_PATH_BYTES;
const SCHEME: &str = "file://";
const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// The exact native format advertised by a future clipboard transport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    UriList,
    GnomeCopiedFiles,
}

/// Lexically checked display text. The referenced
/// file may be missing, a link, or unsuitable; this type cannot attest it.
#[derive(Debug, PartialEq, Eq)]
pub struct DisplayPath(String);

impl DisplayPath {
    pub fn as_text(&self) -> &str {
        &self.0
    }
}

/// An offer's accepted text rows, in first occurrence order. This does not
/// carry the originating marker, source process, selection owner or rights.
#[derive(Debug, PartialEq, Eq)]
pub struct DisplayOffer {
    rows: Vec<DisplayPath>,
}

impl DisplayOffer {
    pub fn rows(&self) -> &[DisplayPath] {
        &self.rows
    }
}

/// Encoded copy-reference offers only, not file contents. No clipboard
/// publication or path validation beyond the lexical subset happens here.
#[derive(Debug, PartialEq, Eq)]
pub struct CopyPayloads {
    pub uri_list: Vec<u8>,
    pub gnome_copied_files: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodecError {
    InvalidEncoding,
    InvalidGnomeHeader,
    InvalidUri,
    UnsupportedPath,
    TooLarge,
    TooManyRecords,
    Empty,
    DuplicatePath,
}

/// Accept RFC 2483 URI-list record separators and comments, or the GNOME
/// copied-files header. A GNOME "cut" header is accepted for compatibility
/// and discarded: identical paths decode identically for either header.
pub fn decode(format: Format, bytes: &[u8]) -> Result<DisplayOffer, CodecError> {
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(CodecError::TooLarge);
    }
    // A native selection provider may append one customary terminal NUL.
    // No NUL is allowed within a record or in a comment.
    let text = std::str::from_utf8(bytes.strip_suffix(&[0]).unwrap_or(bytes))
        .map_err(|_| CodecError::InvalidEncoding)?;
    let mut records = text.lines();
    if format == Format::GnomeCopiedFiles && !matches!(records.next(), Some("copy" | "cut")) {
        return Err(CodecError::InvalidGnomeHeader);
    }
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut count = 0;
    for record in records {
        if record.chars().any(disallowed_display_character) {
            return Err(CodecError::InvalidEncoding);
        }
        if record.is_empty() || (format == Format::UriList && record.starts_with('#')) {
            continue;
        }
        count += 1;
        if count > MAX_RECORDS {
            return Err(CodecError::TooManyRecords);
        }
        let path = decode_uri(record)?;
        if seen.insert(path.clone()) {
            rows.push(DisplayPath(path));
        }
    }
    if rows.is_empty() {
        return Err(CodecError::Empty);
    }
    Ok(DisplayOffer { rows })
}

/// Encode original absolute path text as copy-reference data. This is pure:
/// it does not prove that passed text names any file or can safely be offered.
pub fn encode_copy(paths: &[&str]) -> Result<CopyPayloads, CodecError> {
    if paths.is_empty() {
        return Err(CodecError::Empty);
    }
    if paths.len() > MAX_RECORDS {
        return Err(CodecError::TooManyRecords);
    }
    let mut seen = HashSet::with_capacity(paths.len());
    let mut uri_list = Vec::new();
    let mut gnome = b"copy".to_vec();
    for &path in paths {
        check_path_text(path)?;
        if !seen.insert(path) {
            return Err(CodecError::DuplicatePath);
        }
        let mut uri = SCHEME.as_bytes().to_vec();
        for byte in path.bytes() {
            // Emit a deterministic URI: keep only unreserved bytes and path
            // separators literal. Reserved Linux filename bytes are escaped.
            if is_unreserved(byte) || byte == b'/' {
                uri.push(byte);
            } else {
                uri.extend([b'%', HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]]);
            }
        }
        if uri_list.len() + uri.len() + 2 > MAX_PAYLOAD_BYTES
            || gnome.len() + uri.len() + 1 > MAX_PAYLOAD_BYTES
        {
            return Err(CodecError::TooLarge);
        }
        uri_list.extend_from_slice(&uri);
        uri_list.extend_from_slice(b"\r\n");
        gnome.push(b'\n');
        gnome.extend_from_slice(&uri);
    }
    Ok(CopyPayloads {
        uri_list,
        gnome_copied_files: gnome,
    })
}

fn decode_uri(uri: &str) -> Result<String, CodecError> {
    if uri.len() > MAX_URI_BYTES {
        return Err(CodecError::TooLarge);
    }
    let rest = uri.strip_prefix(SCHEME).ok_or(CodecError::InvalidUri)?;
    let path_start = rest.find('/').ok_or(CodecError::InvalidUri)?;
    let (authority, path) = rest.split_at(path_start);
    if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
        return Err(CodecError::InvalidUri);
    }
    let mut input = path.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = input.next() {
        let next = if byte == b'%' {
            let hi = input
                .next()
                .and_then(from_hex)
                .ok_or(CodecError::InvalidUri)?;
            let lo = input
                .next()
                .and_then(from_hex)
                .ok_or(CodecError::InvalidUri)?;
            let value = (hi << 4) | lo;
            // Escaping a separator would change the URI's structure.
            if value == b'/' {
                return Err(CodecError::InvalidUri);
            }
            value
        } else if byte == b'/' || is_pchar(byte) {
            byte
        } else {
            // Raw non-ASCII, space, query and fragment are not path syntax.
            return Err(CodecError::InvalidUri);
        };
        if decoded.len() == MAX_PATH_BYTES {
            return Err(CodecError::TooLarge);
        }
        decoded.push(next);
    }
    let path = String::from_utf8(decoded).map_err(|_| CodecError::InvalidEncoding)?;
    check_path_text(&path)?;
    Ok(path)
}

fn check_path_text(path: &str) -> Result<(), CodecError> {
    if path.len() > MAX_PATH_BYTES {
        return Err(CodecError::TooLarge);
    }
    let relative = path.strip_prefix('/').ok_or(CodecError::UnsupportedPath)?;
    // Check the original spelling. Path normalizers can otherwise hide
    // a dot, another root slash, or a trailing separator.
    if relative
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
        || path.chars().any(disallowed_display_character)
        || ["proc", "sys", "dev"].contains(&relative.split('/').next().unwrap_or(""))
    {
        return Err(CodecError::UnsupportedPath);
    }
    Ok(())
}

fn disallowed_display_character(character: char) -> bool {
    // Reject controls, line separators and direction overrides rather than
    // silently stripping or replacing anything in potentially hostile text.
    character.is_control()
        || matches!(
            character,
            '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}'
        )
}

fn from_hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

fn is_pchar(byte: u8) -> bool {
    is_unreserved(byte)
        || matches!(
            byte,
            b'!' | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(offer: &DisplayOffer) -> Vec<&str> {
        offer.rows().iter().map(DisplayPath::as_text).collect()
    }

    #[test]
    fn decodes_local_uri_list_preserving_first_order_and_exact_names() {
        let offer = decode(
            Format::UriList,
            b"# comment\r\n\r\nfile://LOCALHOST/tmp/space%20%28x%29\r\nfile:///tmp/%CE%B2%2bplus?bad",
        );
        assert_eq!(offer, Err(CodecError::InvalidUri));
        let offer = decode(
            Format::UriList,
            b"# comment\r\n\r\nfile://LOCALHOST/tmp/space%20%28x%29\r\nfile:///tmp/%CE%B2+plus\nfile:///tmp/space%20(x)\nfile:///tmp/literal%252F\0",
        ).unwrap();
        assert_eq!(
            texts(&offer),
            ["/tmp/space (x)", "/tmp/β+plus", "/tmp/literal%2F"]
        );
    }

    #[test]
    fn gnome_cut_and_copy_decode_to_identical_inert_rows() {
        let copy = decode(Format::GnomeCopiedFiles, b"copy\nfile:///tmp/Memo\n").unwrap();
        let cut = decode(Format::GnomeCopiedFiles, b"cut\r\nfile:///tmp/Memo\0").unwrap();
        assert_eq!(copy, cut);
        assert_eq!(texts(&copy), ["/tmp/Memo"]);
        for input in [
            b"move\n".as_slice(),
            b" copy\n",
            b"\ncopy\n",
            b"Copy\n",
            b"",
        ] {
            assert_eq!(
                decode(Format::GnomeCopiedFiles, input),
                Err(CodecError::InvalidGnomeHeader)
            );
        }
        assert_eq!(
            decode(Format::GnomeCopiedFiles, b"cut\n# not a GNOME URI"),
            Err(CodecError::InvalidUri)
        );
    }

    #[test]
    fn encodes_both_copy_formats_without_loss_or_marker_roundtrip() {
        let paths = [
            "/tmp/β idea #?+%.txt",
            "/tmp/back\\slash",
            "/tmp/notes: one",
        ];
        let encoded = encode_copy(&paths).unwrap();
        assert_eq!(encoded.uri_list, b"file:///tmp/%CE%B2%20idea%20%23%3F%2B%25.txt\r\nfile:///tmp/back%5Cslash\r\nfile:///tmp/notes%3A%20one\r\n");
        assert_eq!(encoded.gnome_copied_files, b"copy\nfile:///tmp/%CE%B2%20idea%20%23%3F%2B%25.txt\nfile:///tmp/back%5Cslash\nfile:///tmp/notes%3A%20one");
        let ordinary = decode(Format::UriList, &encoded.uri_list).unwrap();
        let gnome = decode(Format::GnomeCopiedFiles, &encoded.gnome_copied_files).unwrap();
        assert_eq!(ordinary, gnome);
        assert_eq!(texts(&ordinary), paths);
        assert_eq!(
            encode_copy(&["/tmp/same", "/tmp/same"]),
            Err(CodecError::DuplicatePath)
        );
    }

    #[test]
    fn rejects_remote_ambiguous_and_non_file_uri_forms() {
        for text in [
            "file://server.example/tmp/a",
            "file://user@localhost/tmp/a",
            "file://localhost:1/tmp/a",
            "file://%6cocalhost/tmp/a",
            "file://localhost",
            "file://LOCALHOST./tmp/a",
            "file://127.0.0.1/tmp/a",
            "file:/tmp/a",
            "FILE:///tmp/a",
            "https://localhost/tmp/a",
            "smb://host/share/a",
            "/tmp/a",
            "file:///tmp/a#fragment",
            "file:///tmp/a?query",
            "file:///tmp/raw space",
            "file:///tmp/raw\\backslash",
            "file:///tmp/rawβ",
            "file:///tmp/%",
            "file:///tmp/%zz",
            "file:///tmp/%F",
            "file:///tmp/%2fslash",
        ] {
            assert_eq!(
                decode(Format::UriList, text.as_bytes()),
                Err(CodecError::InvalidUri),
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_special_path_components_and_invisible_text() {
        for (uri, path) in [
            ("file:///", "/"),
            ("file:////tmp/a", "//tmp/a"),
            ("file:///tmp//a", "/tmp//a"),
            ("file:///tmp/a/", "/tmp/a/"),
            ("file:///tmp/%2e/a", "/tmp/./a"),
            ("file:///tmp/.%2E/a", "/tmp/../a"),
            ("file:///p%72oc/self/status", "/proc/self/status"),
            ("file:///sys/power", "/sys/power"),
            ("file:///dev/random", "/dev/random"),
            ("file:///tmp/%00name", "/tmp/\0name"),
            ("file:///tmp/%7fname", "/tmp/\u{007f}name"),
            ("file:///tmp/%C2%85name", "/tmp/\u{0085}name"),
            ("file:///tmp/%E2%80%AEname", "/tmp/\u{202e}name"),
            ("file:///tmp/%E2%80%A8name", "/tmp/\u{2028}name"),
        ] {
            assert_eq!(
                decode(Format::UriList, uri.as_bytes()),
                Err(CodecError::UnsupportedPath),
                "{uri}"
            );
            assert_eq!(
                encode_copy(&[path]),
                Err(CodecError::UnsupportedPath),
                "{uri}"
            );
        }
        for bytes in [
            b"file:///tmp/x\0\0".as_slice(),
            b"file:///tmp/\xFF",
            b"file:///tmp/%FF",
            b"# comment\rgarbage\nfile:///tmp/x",
            b"# comment\0x\nfile:///tmp/x",
        ] {
            assert_eq!(
                decode(Format::UriList, bytes),
                Err(CodecError::InvalidEncoding),
                "{bytes:?}"
            );
        }
        let near = decode(Format::UriList, b"file:///devoid/a\nfile:///sys-backup/a").unwrap();
        assert_eq!(texts(&near), ["/devoid/a", "/sys-backup/a"]);
    }

    #[test]
    fn bounds_payload_path_and_record_count_including_duplicates() {
        let too_large = vec![0; MAX_PAYLOAD_BYTES + 1];
        assert_eq!(
            decode(Format::UriList, &too_large),
            Err(CodecError::TooLarge)
        );
        let duplicate_rows = b"file:///tmp/same\n".repeat(MAX_RECORDS + 1);
        assert_eq!(
            decode(Format::UriList, &duplicate_rows),
            Err(CodecError::TooManyRecords)
        );
        assert_eq!(
            encode_copy(&vec!["/tmp/same"; MAX_RECORDS + 1]),
            Err(CodecError::TooManyRecords)
        );
        let exact = format!("/{}", "a".repeat(MAX_PATH_BYTES - 1));
        assert_eq!(
            texts(&decode(Format::UriList, &encode_copy(&[&exact]).unwrap().uri_list).unwrap()),
            [&exact]
        );
        let too_long = format!("{exact}a");
        assert_eq!(
            decode(Format::UriList, format!("file://{too_long}").as_bytes()),
            Err(CodecError::TooLarge)
        );
        assert_eq!(encode_copy(&[&too_long]), Err(CodecError::TooLarge));
        let bodies = (0..500)
            .map(|index| format!("/{index:04}/{}", "β".repeat(2000)))
            .collect::<Vec<_>>();
        let references = bodies.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(encode_copy(&references), Err(CodecError::TooLarge));
    }

    #[test]
    fn empty_offers_are_not_actionable() {
        assert_eq!(
            decode(Format::UriList, b"# comment\r\n\r\n"),
            Err(CodecError::Empty)
        );
        assert_eq!(
            decode(Format::GnomeCopiedFiles, b"copy\n"),
            Err(CodecError::Empty)
        );
        assert_eq!(encode_copy(&[]), Err(CodecError::Empty));
    }
}
