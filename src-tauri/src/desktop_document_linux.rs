//! Linux document checks shared by desktop integrations. This module has no
//! launcher, GTK, GLib, process execution, or association-writing API.
use crate::workspace_paths_linux;
use std::{
    fs::{File, Metadata},
    io::{Read, Seek},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const SNIFF_BYTES: u64 = 16 * 1024;
const CHANGED: &str = "The file changed. Open it again from its current folder.";
const PROGRAM: &str = "Wanderer does not open programs, scripts, or launchers on Linux.";

/// Trusted platform MIME implementation. The optional filename is a type
/// hint only: sniff the bytes supplied from the checked handle, never reopen
/// the pathname for content. Failures stop the handoff.
pub trait MimeProvider {
    type ContentType: AsRef<str>;

    fn guess(&self, name: Option<&Path>, sample: &[u8]) -> Result<Self::ContentType, String>;
    fn is_a(&self, kind: &str, base: &str) -> Result<bool, String>;
}

#[derive(PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn read(file: &File) -> Result<Self, String> {
        let metadata = file.metadata().map_err(|_| "This file is unavailable")?;
        Ok(Self::of(&metadata))
    }

    fn of(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            mode: metadata.mode(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

pub struct CheckedDocument {
    path: PathBuf,
    held: File,
    stamp: Stamp,
    content_type: String,
}

impl CheckedDocument {
    pub fn prepare<P: MimeProvider>(path: PathBuf, mime: &P) -> Result<Self, String> {
        if !path.is_absolute()
            || ["/proc", "/sys", "/dev"]
                .iter()
                .any(|&root| path.starts_with(root))
            || !path.to_str().is_some_and(|value| !value.contains('\0'))
        {
            return Err("Choose an ordinary local file".into());
        }
        if is_program_extension(&path) {
            return Err(PROGRAM.into());
        }
        let held = workspace_paths_linux::regular_file(&path)?;
        let stamp = Stamp::read(&held)?;
        if stamp.mode & 0o111 != 0 {
            return Err(PROGRAM.into());
        }
        let prefix = sample(&held)?;
        let sniffed = mime.guess(None, &prefix)?;
        let content_type = mime.guess(Some(&path), &prefix)?;
        if prefix.starts_with(b"#!")
            || prefix.starts_with(b"\x7fELF")
            || desktop_header(&prefix)
            || is_program_type(mime, sniffed.as_ref())?
            || is_program_type(mime, content_type.as_ref())?
        {
            return Err(PROGRAM.into());
        }
        if Stamp::read(&held)? != stamp {
            return Err(CHANGED.into());
        }
        Ok(Self {
            path,
            held,
            stamp,
            content_type: content_type.as_ref().to_owned(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// Rebind immediately before an explicitly approved handoff. Keep the
    /// returned handle alive alongside the original through the launch call.
    pub fn verify(&self) -> Result<File, String> {
        // Keep the original identity alive during the chooser and bind the
        // exact, no-link name again right before handoff. The recipient opens
        // an ordinary local path in its own process after handoff.
        let rebound = workspace_paths_linux::regular_file(&self.path).map_err(|_| CHANGED)?;
        if Stamp::read(&self.held)? != self.stamp || Stamp::read(&rebound)? != self.stamp {
            return Err(CHANGED.into());
        }
        Ok(rebound)
    }
}

fn sample(mut file: &File) -> Result<Vec<u8>, String> {
    // No file contents are sent to GTK or the frontend; look at a prefix of
    // the checked handle only for system MIME matching and launch safeguards.
    file.rewind()
        .map_err(|_| "This file could not be checked")?;
    let mut prefix = Vec::new();
    file.take(SNIFF_BYTES)
        .read_to_end(&mut prefix)
        .map_err(|_| "This file could not be checked")?;
    Ok(prefix)
}

fn desktop_header(data: &[u8]) -> bool {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    data.split(|&byte| byte == b'\n')
        .map(|line| line.trim_ascii())
        .find(|line| !line.is_empty() && !line.starts_with(b"#"))
        .is_some_and(|line| line == b"[Desktop Entry]")
}

pub(crate) fn is_program_extension(path: &Path) -> bool {
    let suffix = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    matches!(
        suffix.to_ascii_lowercase().as_str(),
        "exe"
            | "com"
            | "dll"
            | "scr"
            | "pif"
            | "msi"
            | "msp"
            | "appimage"
            | "desktop"
            | "lnk"
            | "url"
            | "webloc"
            | "command"
            | "jar"
            | "class"
            | "sh"
            | "bash"
            | "zsh"
            | "ksh"
            | "fish"
            | "csh"
            | "tcsh"
            | "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "vbs"
            | "vbe"
            | "wsf"
            | "wsh"
            | "hta"
    )
}

fn is_program_type<P: MimeProvider>(mime: &P, kind: &str) -> Result<bool, String> {
    // GLib's broader can-be-executable flag includes plain text. Check the
    // program/launcher families without excluding ordinary text documents.
    for base in [
        "application/x-executable",
        "application/x-pie-executable",
        "application/x-sharedlib",
        "application/vnd.microsoft.portable-executable",
        "application/x-ms-dos-executable",
        "application/x-msdownload",
        "application/x-msi",
        "application/x-desktop",
        "application/x-ms-shortcut",
        "application/x-shellscript",
        "text/x-shellscript",
        "application/x-java-archive",
        "application/java-archive",
        "application/x-iso9660-appimage",
        "application/vnd.appimage",
    ] {
        if mime.is_a(kind, base)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let folder = std::env::temp_dir()
                .join(format!("wanderer-document-{}-{time}", std::process::id(),));
            fs::create_dir(&folder).unwrap();
            Self(fs::canonicalize(folder).unwrap())
        }

        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    type Sniff = (Option<PathBuf>, Vec<u8>);

    struct FixtureMime {
        sniffed: &'static str,
        named: &'static str,
        calls: RefCell<Vec<Sniff>>,
        fail: bool,
    }
    impl Default for FixtureMime {
        fn default() -> Self {
            Self {
                sniffed: "text/plain",
                named: "text/plain",
                calls: RefCell::default(),
                fail: false,
            }
        }
    }
    impl MimeProvider for FixtureMime {
        type ContentType = &'static str;

        fn guess(&self, name: Option<&Path>, sample: &[u8]) -> Result<Self::ContentType, String> {
            self.calls
                .borrow_mut()
                .push((name.map(Path::to_path_buf), sample.to_owned()));
            Ok(if name.is_some() {
                self.named
            } else {
                self.sniffed
            })
        }

        fn is_a(&self, kind: &str, base: &str) -> Result<bool, String> {
            if self.fail {
                Err("MIME provider unavailable".into())
            } else {
                // Exercise subtype matching independent of exact string
                // equality, as the real GIO provider does.
                Ok(kind == base
                    || (kind == "fixture/pe-alias"
                        && base == "application/vnd.microsoft.portable-executable"))
            }
        }
    }

    #[test]
    fn samples_only_the_fixed_prefix_twice_and_keeps_the_verified_handle() {
        let tmp = Fixture::new();
        let prefix = vec![b's'; SNIFF_BYTES as usize];
        let mut bytes = prefix.clone();
        bytes.extend_from_slice(b"not sampled");
        let path = tmp.write("Synthetic note with spaces.txt", &bytes);
        let mime = FixtureMime {
            named: "text/markdown",
            ..Default::default()
        };
        let checked = CheckedDocument::prepare(path.clone(), &mime).unwrap();
        assert_eq!(checked.path(), path);
        assert_eq!(checked.content_type(), "text/markdown");
        assert_eq!(
            *mime.calls.borrow(),
            [(None, prefix.clone()), (Some(path), prefix)],
        );
        let rebound = checked.verify().unwrap();
        assert_eq!(Stamp::read(&rebound).unwrap().length, bytes.len() as u64);
    }

    #[test]
    fn executable_mode_suffix_and_known_launch_headers_are_refused() {
        let tmp = Fixture::new();
        let mime = FixtureMime::default();
        for name in [
            "blocked.desktop",
            "blocked.APPIMAGE",
            "blocked.sh",
            "blocked.exe",
        ] {
            let path = tmp.write(name, b"fixture");
            let Err(error) = CheckedDocument::prepare(path, &mime) else {
                panic!("accepted {name}")
            };
            assert_eq!(error, PROGRAM);
        }
        let path = tmp.write("marked executable.txt", b"fixture");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let Err(error) = CheckedDocument::prepare(path, &mime) else {
            panic!("accepted execute bit")
        };
        assert_eq!(error, PROGRAM);
        assert!(mime.calls.borrow().is_empty());

        for (index, prefix) in [
            b"#! inert marker\n".as_slice(),
            b"\x7fELF fixture bytes",
            b"\xef\xbb\xbf# comment\n\n [Desktop Entry]\n",
        ]
        .into_iter()
        .enumerate()
        {
            let path = tmp.write(&format!("header-{index}.txt"), prefix);
            let Err(error) = CheckedDocument::prepare(path, &mime) else {
                panic!("accepted header {index}")
            };
            assert_eq!(error, PROGRAM);
        }
    }

    #[test]
    fn both_name_and_content_mime_can_refuse_and_provider_failure_is_closed() {
        let tmp = Fixture::new();
        let path = tmp.write("ordinary-named.txt", b"synthetic test bytes");
        for mime in [
            FixtureMime {
                sniffed: "fixture/pe-alias",
                ..Default::default()
            },
            FixtureMime {
                named: "application/x-desktop",
                ..Default::default()
            },
            FixtureMime {
                fail: true,
                ..Default::default()
            },
        ] {
            let Err(error) = CheckedDocument::prepare(path.clone(), &mime) else {
                panic!("accepted unsafe MIME")
            };
            assert_eq!(
                error,
                if mime.fail {
                    "MIME provider unavailable"
                } else {
                    PROGRAM
                }
            );
            assert_eq!(mime.calls.borrow().len(), 2);
        }
    }

    #[test]
    fn refuses_linked_paths_and_replaced_or_edited_documents() {
        let tmp = Fixture::new();
        let path = tmp.write("plain.txt", b"fixture");
        let mime = FixtureMime::default();
        let link = tmp.0.join("linked.txt");
        symlink(&path, &link).unwrap();
        assert!(CheckedDocument::prepare(link, &mime).is_err());
        let alias = tmp.0.join("alias");
        symlink(&tmp.0, &alias).unwrap();
        assert!(CheckedDocument::prepare(alias.join("plain.txt"), &mime).is_err());
        for invalid in ["relative.txt", "file:///tmp/test.txt", "/proc/self/status"] {
            assert!(CheckedDocument::prepare(PathBuf::from(invalid), &mime).is_err());
        }
        assert!(mime.calls.borrow().is_empty());

        let reviewed = CheckedDocument::prepare(path.clone(), &mime).unwrap();
        fs::rename(&path, tmp.0.join("original.txt")).unwrap();
        fs::write(&path, b"fixture").unwrap();
        assert_eq!(reviewed.verify().unwrap_err(), CHANGED);
        let edited = CheckedDocument::prepare(path.clone(), &mime).unwrap();
        fs::write(path, b"changed length").unwrap();
        assert_eq!(edited.verify().unwrap_err(), CHANGED);
    }

    #[test]
    fn refuses_a_change_during_the_mime_checks() {
        struct EditingProvider<'a>(&'a Path);
        impl MimeProvider for EditingProvider<'_> {
            type ContentType = &'static str;
            fn guess(
                &self,
                name: Option<&Path>,
                _sample: &[u8],
            ) -> Result<Self::ContentType, String> {
                if name.is_some() {
                    fs::write(self.0, b"altered test bytes while determining MIME").unwrap();
                }
                Ok("text/plain")
            }
            fn is_a(&self, _kind: &str, _base: &str) -> Result<bool, String> {
                Ok(false)
            }
        }
        let tmp = Fixture::new();
        let path = tmp.write("not stable.txt", b"fixture");
        let Err(error) = CheckedDocument::prepare(path.clone(), &EditingProvider(&path)) else {
            panic!("accepted bytes changed after sampling");
        };
        assert_eq!(error, CHANGED);
    }
}
