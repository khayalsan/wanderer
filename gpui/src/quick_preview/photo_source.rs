//! An observational receipt for an existing Linux photo preview read.
//! Neither possession of this receipt nor revalidation grants write authority.
//! Nothing here opens a file for data except the existing caller-provided
//! preview handle; later revalidation uses metadata and names only.
use crate::{
    editor_save_as::open_beneath, image_preview, operation_linux_io::mount_id,
    workspace_paths_linux as paths,
};
use std::{
    fs::{File, Metadata},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};

#[cfg(feature = "ui")]
pub(super) mod frame;

const UNAVAILABLE: &str =
    "Crop requires an ordinary, unlinked photo in a checked local Home folder you control.";
const CHANGED: &str = "The photo or its folder changed. Reopen Quick Preview before cropping.";

#[derive(Eq, PartialEq)]
struct Object {
    mount: String,
    device: u64,
    inode: u64,
}

impl Object {
    fn of(file: &File, metadata: &Metadata) -> Result<Self, String> {
        if metadata.ino() == 0 {
            return Err(UNAVAILABLE.into());
        }
        Ok(Self {
            mount: mount_id(file)?,
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }

    fn same_volume(&self, other: &Self) -> bool {
        self.mount == other.mount && self.device == other.device
    }
}

fn exact_name(file: &File, path: &Path) -> Result<(), String> {
    if paths::checked_path(file, path)?.as_os_str() != path.as_os_str() {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn owner_controlled(meta: &Metadata) -> bool {
    // SAFETY: geteuid has no arguments or memory preconditions. Linux mode
    // group bits also reflect the effective POSIX ACL mask, when present.
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0
}

struct Folder {
    name: PathBuf,
    held: File,
    object: Object,
}

impl Folder {
    fn identity(file: &File, path: &Path) -> Result<Object, String> {
        exact_name(file, path)?;
        paths::verify_write_directory(file, path)?;
        let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
        if !meta.is_dir() || !owner_controlled(&meta) {
            return Err(UNAVAILABLE.into());
        }
        Object::of(file, &meta)
    }

    fn bind(name: &Path, held: File) -> Result<Self, String> {
        Ok(Self {
            object: Self::identity(&held, name)?,
            name: name.to_owned(),
            held,
        })
    }

    fn verify(&self, rebound: &File) -> Result<(), String> {
        if Self::identity(&self.held, &self.name)? != self.object
            || Self::identity(rebound, &self.name)? != self.object
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

#[derive(Eq, PartialEq)]
struct Stamp {
    object: Object,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    mode: u32,
    owner: u32,
    group: u32,
}

impl Stamp {
    fn of(file: &File, path: &Path) -> Result<Self, String> {
        exact_name(file, path)?;
        let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
        if !meta.is_file()
            || !owner_controlled(&meta)
            || meta.mode() & 0o7111 != 0
            || meta.nlink() != 1
            || !(1..=image_preview::MAX_BYTES).contains(&meta.len())
        {
            return Err(UNAVAILABLE.into());
        }
        Ok(Self {
            object: Object::of(file, &meta)?,
            length: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
            mode: meta.mode(),
            owner: meta.uid(),
            group: meta.gid(),
        })
    }
}

fn components(home: &Path, source: &Path) -> Result<(PathBuf, PathBuf), String> {
    if !home.is_absolute() || home == Path::new("/") || image_preview::format(source).is_none() {
        return Err(UNAVAILABLE.into());
    }
    let relative = source.strip_prefix(home).map_err(|_| UNAVAILABLE)?;
    if relative.components().any(|component| {
        !matches!(component, Component::Normal(name)
            if name.to_str().is_some_and(|s| !s.starts_with('.') && !s.chars().any(char::is_control)))
    }) {
        return Err(UNAVAILABLE.into());
    }
    let parent = relative.parent().ok_or(UNAVAILABLE)?;
    let leaf = relative.file_name().ok_or(UNAVAILABLE)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    Ok((parent.to_owned(), PathBuf::from(leaf)))
}

fn parent_at(home: &File, relative: &Path) -> Result<File, String> {
    open_beneath(home, relative, libc::O_PATH | libc::O_DIRECTORY, 0)
}

struct Binding {
    home: Folder,
    parent: Folder,
    parent_relative: PathBuf,
    source: PathBuf,
    leaf: PathBuf,
    held: File,
    stamp: Stamp,
}

impl Binding {
    fn verify(&self) -> Result<(), String> {
        let home = paths::directory(&self.home.name)?;
        self.home.verify(&home)?;
        let parent = parent_at(&home, &self.parent_relative)?;
        self.parent.verify(&parent)?;
        // O_PATH never opens a substituted FIFO or device for data.
        let visible = open_beneath(&parent, &self.leaf, libc::O_PATH, 0)?;
        if Stamp::of(&visible, &self.source)? != self.stamp
            || Stamp::of(&self.held, &self.source)? != self.stamp
        {
            return Err(CHANGED.into());
        }
        exact_name(&self.parent.held, &self.parent.name)?;
        exact_name(&self.home.held, &self.home.name)
    }
}

/// Can only become a receipt by running the existing preview read on the
/// original descriptor it was bound to. Never call this from a later Save.
pub(super) struct PreparedSource(Binding);

impl PreparedSource {
    /// `home` is the browser's already checked Home scope, not user input.
    /// `original` is the exact handle of the explicit preview operation,
    /// supplied before reading bytes. A denied crop receipt must not expand
    /// access or change the existing read-only Quick Preview path policy.
    pub(super) fn bind(home: &Path, source: &Path, original: &File) -> Result<Self, String> {
        let bind = || -> Result<Binding, String> {
            let (parent_relative, leaf) = components(home, source)?;
            let home = Folder::bind(home, paths::directory(home)?)?;
            let parent = Folder::bind(
                source.parent().ok_or(UNAVAILABLE)?,
                parent_at(&home.held, &parent_relative)?,
            )?;
            let stamp = Stamp::of(original, source)?;
            if !parent.object.same_volume(&home.object) || !stamp.object.same_volume(&parent.object)
            {
                return Err(UNAVAILABLE.into());
            }
            let binding = Binding {
                home,
                parent,
                parent_relative,
                source: source.to_owned(),
                leaf,
                held: original.try_clone().map_err(|_| UNAVAILABLE)?,
                stamp,
            };
            binding.verify()?;
            Ok(binding)
        };
        bind().map(Self).map_err(|_| UNAVAILABLE.into())
    }

    pub(super) fn read(self) -> Result<(super::Data, SourceReceipt), String> {
        let length = self.0.stamp.length;
        self.read_with(|path, held| {
            let data = super::read_plain(path, held)?;
            match &data {
                super::Data::Raster { bytes, .. } if bytes.len() as u64 == length => Ok(data),
                _ => Err(CHANGED.into()),
            }
        })
    }

    fn read_with<T>(
        self,
        load: impl FnOnce(&Path, File) -> Result<T, String>,
    ) -> Result<(T, SourceReceipt), String> {
        let binding = self.0;
        binding.verify().map_err(|_| CHANGED)?;
        let result = load(
            &binding.source,
            binding.held.try_clone().map_err(|_| UNAVAILABLE)?,
        );
        binding.verify().map_err(|_| CHANGED)?;
        Ok((result?, SourceReceipt(binding)))
    }
}

/// Original checked read identity only. No encoded/decoded bytes are retained
/// here. Pair this with the frame from this very read and discard on scope or
/// frame changes; this is not a pathname lock, hash or a future write permit.
pub(super) struct SourceReceipt(Binding);

impl SourceReceipt {
    pub(super) fn revalidate(&self) -> Result<(), String> {
        self.0.verify().map_err(|_| CHANGED.into())
    }
}

/// Keep optional crop provenance on the sole existing checked read. Binding
/// must happen before read_plain uses this very descriptor. Normal preview
/// does not need crop's stricter Home/parent/source policy. Either way, the
/// caller's outer row check still verifies the held object before and after.
#[cfg(feature = "ui")]
fn read_preview_with_receipt(
    home: &Path,
    source: &Path,
    held: File,
) -> Result<(super::Data, Option<SourceReceipt>), String> {
    let prepared = PreparedSource::bind(home, source, &held).ok();
    let data = super::read_plain(source, held)?;
    let receipt = prepared.and_then(|PreparedSource(binding)| {
        let super::Data::Raster { bytes, .. } = &data else {
            return None;
        };
        (bytes.len() as u64 == binding.stamp.length && binding.verify().is_ok())
            .then_some(SourceReceipt(binding))
    });
    Ok((data, receipt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::Read,
        os::unix::fs::{PermissionsExt, symlink},
    };

    const PNG: &[u8] = include_bytes!("../../../assets/wanderer-icon.png");

    struct Fixture {
        _tmp: tempfile::TempDir,
        home: PathBuf,
        folder: PathBuf,
        source: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path().join("Home");
            let folder = home.join("Photos");
            let source = folder.join("Sample.PNG");
            fs::create_dir_all(&folder).unwrap();
            fs::write(&source, PNG).unwrap();
            Self {
                _tmp: tmp,
                home,
                folder,
                source,
            }
        }

        fn bind(&self) -> Result<PreparedSource, String> {
            PreparedSource::bind(
                &self.home,
                &self.source,
                &paths::regular_file(&self.source)?,
            )
        }

        fn receipt(&self) -> SourceReceipt {
            let (data, receipt) = self.bind().unwrap().read().unwrap();
            assert!(
                matches!(data, super::super::Data::Raster { bytes, png: true } if bytes == PNG)
            );
            receipt
        }
    }

    #[test]
    fn binds_the_existing_read_and_only_observes_the_same_source_and_parent() {
        let fixture = Fixture::new();
        let receipt = fixture.receipt();
        assert_eq!(receipt.revalidate(), Ok(()));
        // Directory metadata is not a snapshot of its entries.
        fs::write(fixture.folder.join("Unrelated.txt"), b"other").unwrap();
        assert_eq!(receipt.revalidate(), Ok(()));
        assert_eq!(fs::read(&fixture.source).unwrap(), PNG);
        assert_eq!(fs::read_dir(&fixture.folder).unwrap().count(), 2);

        let at_home = fixture.home.join("Home photo.png");
        fs::write(&at_home, PNG).unwrap();
        let source = paths::regular_file(&at_home).unwrap();
        let (_, receipt) = PreparedSource::bind(&fixture.home, &at_home, &source)
            .unwrap()
            .read()
            .unwrap();
        assert_eq!(receipt.revalidate(), Ok(()));
    }

    #[test]
    fn no_receipt_on_same_name_replacement_during_the_one_read() {
        let fixture = Fixture::new();
        let prepared = fixture.bind().unwrap();
        let read = prepared.read_with(|path, mut original| {
            let mut bytes = Vec::new();
            original.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, PNG);
            fs::rename(path, path.with_file_name("Previous.png")).unwrap();
            fs::write(path, PNG).unwrap();
            Ok(bytes)
        });
        assert!(matches!(read, Err(ref error) if error == CHANGED));
    }

    #[test]
    fn refuses_content_edits_same_bytes_replacements_and_changed_folders() {
        let fixture = Fixture::new();
        let receipt = fixture.receipt();
        fs::write(&fixture.source, b"different").unwrap();
        assert_eq!(receipt.revalidate(), Err(CHANGED.into()));

        let fixture = Fixture::new();
        let receipt = fixture.receipt();
        fs::rename(&fixture.source, fixture.folder.join("Previous.png")).unwrap();
        fs::write(&fixture.source, PNG).unwrap();
        assert_eq!(receipt.revalidate(), Err(CHANGED.into()));

        let fixture = Fixture::new();
        let receipt = fixture.receipt();
        fs::rename(&fixture.folder, fixture.home.join("Moved")).unwrap();
        fs::create_dir(&fixture.folder).unwrap();
        fs::write(&fixture.source, PNG).unwrap();
        assert_eq!(receipt.revalidate(), Err(CHANGED.into()));
    }

    #[test]
    fn rejects_mismatched_handles_aliases_multiplicity_and_untrusted_parent() {
        let fixture = Fixture::new();
        let other = fixture.folder.join("Other.png");
        fs::write(&other, PNG).unwrap();
        let other = paths::regular_file(&other).unwrap();
        assert!(PreparedSource::bind(&fixture.home, &fixture.source, &other).is_err());

        let source = paths::regular_file(&fixture.source).unwrap();
        assert!(
            PreparedSource::bind(&fixture.folder.join("not-home"), &fixture.source, &source)
                .is_err()
        );
        let aliased = fixture.folder.join("./Sample.PNG");
        assert!(PreparedSource::bind(&fixture.home, &aliased, &source).is_err());

        let linked = fixture.folder.join("Symlink.png");
        symlink(&fixture.source, &linked).unwrap();
        assert!(PreparedSource::bind(&fixture.home, &linked, &source).is_err());
        let hard = fixture.folder.join("Hardlink.png");
        fs::hard_link(&fixture.source, &hard).unwrap();
        assert!(fixture.bind().is_err());
        fs::remove_file(hard).unwrap();

        let receipt = fixture.receipt();
        fs::set_permissions(&fixture.folder, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(fixture.bind().is_err());
        assert_eq!(receipt.revalidate(), Err(CHANGED.into()));
    }

    #[test]
    fn denied_or_failed_preview_cannot_mint_a_receipt() {
        let fixture = Fixture::new();
        fs::write(&fixture.source, b"not a picture").unwrap();
        assert!(fixture.bind().unwrap().read().is_err());
        fs::write(&fixture.source, []).unwrap();
        assert!(fixture.bind().is_err());
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&fixture.source)
            .unwrap();
        file.set_len(image_preview::MAX_BYTES + 1).unwrap();
        assert!(fixture.bind().is_err());
    }
}
