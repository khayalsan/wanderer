//! Dormant, proposal-only sibling publication. Review never creates a name
//! or a staging inode. Apply consumes both that proposal and that reviewed
//! literal leaf. There is no public arbitrary-byte or arbitrary-path writer.
use super::{
    super::{Binding, CHANGED, Object, exact_name, open_beneath, owner_controlled},
    CropProposal, MAX_PROPOSAL_BYTES,
};
use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{FileExt, MetadataExt},
    },
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const NAME: &str = "Enter one public file name ending in .png.";
const EXISTS: &str = "A file or folder with that name already exists.";
const PARENT: &str =
    "Save Crop needs a checked local folder owned by you that others cannot write to.";
const PRIVATE_STAGE: &str = "This folder does not support verified private photo staging.";
const STOPPED: &str = "Saving the crop stopped before creating a copy.";
const PUBLISH: &str = "The new photo could not be created.";

#[derive(Debug, Eq, PartialEq)]
pub enum CropSaveOutcome {
    Created(PathBuf),
    /// A no-replace link succeeded. A copy may exist even if a later sync
    /// or identity check failed; do not retry or clean up by pathname.
    MayExist,
}

pub(in crate::quick_preview) struct ReviewedCrop {
    proposal: CropProposal,
    directory: File,
    leaf: CString,
    destination: PathBuf,
}

fn checkpoint(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

pub(super) fn leaf_name(name: &str) -> Result<CString, String> {
    let mut parts = Path::new(name).components();
    if name.len() > 200
        || name != name.trim()
        || !name.ends_with(".png")
        || name.starts_with('.')
        || name.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                || "\\/:*?\"<>|".contains(ch)
        })
        || !matches!(parts.next(), Some(Component::Normal(_)))
        || parts.next().is_some()
    {
        return Err(NAME.into());
    }
    CString::new(name).map_err(|_| NAME.into())
}

fn require_private_parent(binding: &Binding, directory: &File) -> Result<(), String> {
    // The receipt ended with an O_PATH parent. This second descriptor is
    // only for the same directory and has the access needed for sync_all.
    binding.parent.verify(directory).map_err(|_| PARENT.into())
}

fn require_absent(directory: &File, leaf: &CStr) -> Result<(), String> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: directory/leaf are held and valid. Link leaves, including
    // dangling ones, count as occupied. No device is opened or link followed.
    let status = unsafe {
        libc::fstatat(
            directory.as_raw_fd(),
            leaf.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if status == 0 {
        return Err(EXISTS.into());
    }
    if io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT) {
        return Err(PARENT.into());
    }
    Ok(())
}

impl CropProposal {
    /// Review one exact sibling leaf. Only descriptors and metadata are
    /// inspected; this does not reserve the destination, stage bytes or write.
    pub(in crate::quick_preview) fn review_destination(
        self,
        name: &str,
    ) -> Result<ReviewedCrop, String> {
        let leaf = leaf_name(name)?;
        self.revalidate()?;
        let binding = &self.original.receipt.0;
        let destination = binding.parent.name.join(name);
        if leaf.as_bytes() == binding.leaf.as_os_str().as_encoded_bytes() {
            return Err(EXISTS.into());
        }
        let directory = open_beneath(
            &binding.parent.held,
            Path::new("."),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )
        .map_err(|_| PARENT)?;
        require_private_parent(binding, &directory)?;
        require_absent(&directory, &leaf)?;
        self.revalidate()?;
        require_private_parent(binding, &directory)?;
        Ok(ReviewedCrop {
            proposal: self,
            directory,
            leaf,
            destination,
        })
    }
}

impl ReviewedCrop {
    /// The full, literal location shown during a later explicit user review.
    pub(in crate::quick_preview) fn destination(&self) -> &Path {
        &self.destination
    }

    fn verify(&self) -> Result<(), String> {
        self.proposal.revalidate()?;
        require_private_parent(&self.proposal.original.receipt.0, &self.directory)
    }

    /// The only publication entry, bound to the single reviewed name and
    /// generated PNG. Once a link succeeds, cancellation cannot unpublish it.
    pub(in crate::quick_preview) fn apply(
        self,
        cancel: &AtomicBool,
    ) -> Result<CropSaveOutcome, String> {
        let stage = StagedCrop::write(&self, cancel)?;
        stage.link_no_replace(cancel)?;
        Ok(stage.outcome())
    }
}

struct StagedCrop<'a> {
    review: &'a ReviewedCrop,
    file: File,
    object: Object,
}

impl<'a> StagedCrop<'a> {
    fn write(review: &'a ReviewedCrop, cancel: &AtomicBool) -> Result<Self, String> {
        checkpoint(cancel)?;
        review.verify()?;
        require_absent(&review.directory, &review.leaf)?;
        if !(1..=MAX_PROPOSAL_BYTES).contains(&review.proposal.png.len()) {
            return Err(PRIVATE_STAGE.into());
        }
        // A sync-capable held directory is a precondition, not something to
        // discover only after publishing. No destination entry exists yet.
        review.directory.sync_all().map_err(|_| PRIVATE_STAGE)?;
        checkpoint(cancel)?;
        // SAFETY: held checked directory and static literal name. O_EXCL
        // must not be combined with O_TMPFILE: that would prohibit linking.
        let fd = unsafe {
            libc::openat(
                review.directory.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(PRIVATE_STAGE.into());
        }
        // SAFETY: openat returned a new owned descriptor.
        let file = unsafe { File::from_raw_fd(fd) };
        let meta = file.metadata().map_err(|_| PRIVATE_STAGE)?;
        let object = Object::of(&file, &meta).map_err(|_| PRIVATE_STAGE)?;
        if !object.same_volume(&review.proposal.original.receipt.0.parent.object) {
            return Err(PRIVATE_STAGE.into());
        }
        let mut stage = Self {
            review,
            file,
            object,
        };
        stage.check_inode(&stage.file, 0, 0)?;
        for chunk in review.proposal.png.chunks(8192) {
            checkpoint(cancel)?;
            stage.file.write_all(chunk).map_err(|_| PRIVATE_STAGE)?;
        }
        checkpoint(cancel)?;
        stage.file.sync_all().map_err(|_| PRIVATE_STAGE)?;
        Ok(stage)
    }

    fn check_inode(&self, file: &File, links: u64, length: u64) -> Result<(), String> {
        let meta = file.metadata().map_err(|_| PRIVATE_STAGE)?;
        // Linux group mode bits reflect the effective POSIX ACL mask when
        // an ACL is present. Do not widen stricter permissions, chmod, or
        // copy source metadata. The filesystem may inherit default ACLs.
        if !meta.is_file()
            || !owner_controlled(&meta)
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != links
            || meta.len() != length
            || Object::of(file, &meta).map_err(|_| PRIVATE_STAGE)? != self.object
        {
            return Err(PRIVATE_STAGE.into());
        }
        Ok(())
    }

    fn length(&self) -> u64 {
        self.review.proposal.png.len() as u64
    }

    fn check_contents(&self, cancel: Option<&AtomicBool>) -> Result<(), String> {
        let mut scratch = [0u8; 8192];
        for (index, expected) in self.review.proposal.png.chunks(scratch.len()).enumerate() {
            if let Some(cancel) = cancel {
                checkpoint(cancel)?;
            }
            self.file
                .read_exact_at(&mut scratch[..expected.len()], (index * 8192) as u64)
                .map_err(|_| PRIVATE_STAGE)?;
            if scratch[..expected.len()] != *expected {
                return Err(PRIVATE_STAGE.into());
            }
        }
        Ok(())
    }

    fn revalidate(&self, cancel: &AtomicBool) -> Result<(), String> {
        checkpoint(cancel)?;
        self.check_inode(&self.file, 0, self.length())?;
        self.check_contents(Some(cancel))?;
        self.review.verify()?;
        self.check_inode(&self.file, 0, self.length())?;
        checkpoint(cancel)
    }

    fn proc_descriptor(&self) -> Result<(File, CString), String> {
        // Use a held real procfs directory, not a caller-provided path or a
        // named stage. Pin it for linkat and verify this entry refers to the
        // same anonymous inode before using the magic link.
        // SAFETY: static path, and O_DIRECTORY/O_PATH cannot open a
        // substituted non-directory for data.
        let fd = unsafe {
            libc::open(
                c"/proc/self/fd".as_ptr(),
                libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(PRIVATE_STAGE.into());
        }
        // SAFETY: open returned a new owned descriptor.
        let proc = unsafe { File::from_raw_fd(fd) };
        let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: held proc descriptor and valid writable statfs output.
        if unsafe { libc::fstatfs(proc.as_raw_fd(), info.as_mut_ptr()) } != 0 {
            return Err(PRIVATE_STAGE.into());
        }
        // SAFETY: successful fstatfs initialized the output.
        if unsafe { info.assume_init() }.f_type as u32 != 0x9fa0 {
            return Err(PRIVATE_STAGE.into());
        }
        let number = CString::new(self.file.as_raw_fd().to_string()).map_err(|_| PRIVATE_STAGE)?;
        // SAFETY: the checked procfs directory and numeric descriptor leaf
        // are held. O_PATH obtains identity without opening the inode for data.
        let fd = unsafe {
            libc::openat(
                proc.as_raw_fd(),
                number.as_ptr(),
                libc::O_PATH | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(PRIVATE_STAGE.into());
        }
        // SAFETY: openat returned a new owned descriptor.
        let same = unsafe { File::from_raw_fd(fd) };
        self.check_inode(&same, 0, self.length())?;
        Ok((proc, number))
    }

    fn link_with(&self, source: &File, leaf: &CStr, flags: i32) -> io::Result<()> {
        // SAFETY: source and destination dirfd are live and both leaf names
        // are valid C strings. The destination leaf is never followed or replaced.
        let status = unsafe {
            libc::linkat(
                source.as_raw_fd(),
                leaf.as_ptr(),
                self.review.directory.as_raw_fd(),
                self.review.leaf.as_ptr(),
                flags,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn link_no_replace(&self, cancel: &AtomicBool) -> Result<(), String> {
        self.revalidate(cancel)?;
        let error = match self.link_with(&self.file, c"", libc::AT_EMPTY_PATH) {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        // Only the unprivileged empty-path refusal permits the equivalent
        // checked procfs route. Never retry after a link succeeds or EEXIST.
        let error = if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::EPERM)) {
            let (proc, number) = self.proc_descriptor()?;
            self.revalidate(cancel)?;
            match self.link_with(&proc, &number, libc::AT_SYMLINK_FOLLOW) {
                Ok(()) => return Ok(()),
                Err(error) => error,
            }
        } else {
            error
        };
        if error.kind() == io::ErrorKind::AlreadyExists {
            Err(EXISTS.into())
        } else {
            Err(PUBLISH.into())
        }
    }

    fn outcome(&self) -> CropSaveOutcome {
        // A successful link cannot be undone here. Attempt both syncs even
        // if either later identity check, or the other sync, fails.
        let file_synced = self.file.sync_all().is_ok();
        let dir_synced = self.review.directory.sync_all().is_ok();
        let confirmed = || -> Result<(), String> {
            self.review.verify()?;
            self.check_inode(&self.file, 1, self.length())?;
            self.check_contents(None)?;
            let leaf = self.review.destination.file_name().ok_or(CHANGED)?;
            let visible = open_beneath(&self.review.directory, Path::new(leaf), libc::O_PATH, 0)?;
            exact_name(&visible, &self.review.destination)?;
            self.check_inode(&visible, 1, self.length())?;
            self.review.verify()
        };
        if file_synced && dir_synced && confirmed().is_ok() {
            CropSaveOutcome::Created(self.review.destination.clone())
        } else {
            CropSaveOutcome::MayExist
        }
    }
}

#[cfg(test)]
pub(super) fn synthetic_transformed_stage_interlock(
    reviewed: ReviewedCrop,
    cancel: &AtomicBool,
    cancel_after_stage: bool,
) {
    // Deliberately pause the existing writer after its anonymous object
    // has been synced, to make both late conditions deterministic.
    let stage = StagedCrop::write(&reviewed, cancel).unwrap();
    let path = reviewed.destination();
    assert!(!path.exists());
    if cancel_after_stage {
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(stage.link_no_replace(cancel).unwrap_err(), STOPPED);
        assert!(!path.exists());
    } else {
        std::fs::write(path, b"synthetic post-stage occupant").unwrap();
        let inode = std::fs::symlink_metadata(path).unwrap().ino();
        assert_eq!(stage.link_no_replace(cancel).unwrap_err(), EXISTS);
        assert_eq!(std::fs::symlink_metadata(path).unwrap().ino(), inode);
        assert_eq!(
            std::fs::read(path).unwrap(),
            b"synthetic post-stage occupant"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        photo_crop::{Field, ImageBounds, PhotoCrop},
        quick_preview::photo_source::PreparedSource,
        workspace_paths_linux as paths,
    };
    use gpui::SvgRenderer;
    use std::{
        fs,
        io::BufReader,
        os::unix::fs::{PermissionsExt, symlink},
        sync::Arc,
    };

    const PIXEL: [u8; 4] = [77, 65, 33, 0];

    struct Fixture {
        _root: tempfile::TempDir,
        home: PathBuf,
        parent: PathBuf,
        source: PathBuf,
        original: Vec<u8>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("Home");
            let parent = home.join("Pictures");
            fs::create_dir_all(&parent).unwrap();
            fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
            let source = parent.join("Original.png");
            let mut original = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut original, 2, 1);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder.write_header().unwrap();
                writer
                    .write_image_data(&[[10u8, 20, 30, 255], PIXEL].concat())
                    .unwrap();
                writer.finish().unwrap();
            }
            fs::write(&source, &original).unwrap();
            Self {
                _root: root,
                home,
                parent,
                source,
                original,
            }
        }

        fn propose(&self) -> CropProposal {
            let running = AtomicBool::new(false);
            let source = paths::regular_file(&self.source).unwrap();
            let draft = PhotoCrop::new(ImageBounds::new(2, 1).unwrap())
                .set_pixel(Field::Width, 1.)
                .unwrap()
                .set_pixel(Field::Left, 1.)
                .unwrap();
            PreparedSource::bind(&self.home, &self.source, &source)
                .unwrap()
                .decode_frame(SvgRenderer::new(Arc::new(())), &running)
                .unwrap()
                .propose_crop(draft, &running)
                .unwrap()
        }

        fn review(&self, name: &str) -> ReviewedCrop {
            self.propose().review_destination(name).unwrap()
        }

        fn entries(&self) -> usize {
            fs::read_dir(&self.parent).unwrap().count()
        }
    }

    #[test]
    fn review_is_read_only_and_apply_creates_exact_private_png() {
        let f = Fixture::new();
        let basename = "Cropped 🧭.png";
        let reviewed = f.review(basename);
        let expected_path = f.parent.join(basename);
        assert_eq!(reviewed.destination(), expected_path);
        assert_eq!(f.entries(), 1);
        assert!(!expected_path.exists());
        drop(reviewed);
        assert_eq!(f.entries(), 1);

        let before = fs::metadata(&f.source).unwrap();
        let reviewed = f.review(basename);
        let expected = reviewed.proposal.png.clone();
        assert_eq!(
            reviewed.apply(&AtomicBool::new(false)).unwrap(),
            CropSaveOutcome::Created(expected_path.clone()),
        );
        assert_eq!(fs::read(&expected_path).unwrap(), expected);
        let file = File::open(expected_path).unwrap();
        let meta = file.metadata().unwrap();
        assert_eq!(meta.mode() & 0o7777, 0o600);
        assert_eq!(meta.nlink(), 1);
        assert_eq!(meta.uid(), before.uid());
        let mut png = png::Decoder::new(BufReader::new(file)).read_info().unwrap();
        assert_eq!((png.info().width, png.info().height), (1, 1));
        let mut pixel = [0; 4];
        assert_eq!(png.next_frame(&mut pixel).unwrap().buffer_size(), 4);
        assert_eq!(pixel, PIXEL);
        let after = fs::metadata(&f.source).unwrap();
        let stamp = |m: std::fs::Metadata| {
            (
                m.ino(),
                m.mode(),
                m.nlink(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec(),
            )
        };
        assert_eq!(stamp(before), stamp(after));
        assert_eq!(fs::read(&f.source).unwrap(), f.original);
        assert_eq!(f.entries(), 2);
    }

    #[test]
    fn rejects_unsafe_names_occupied_leaves_and_final_link_collision() {
        let f = Fixture::new();
        for name in [
            "",
            ".Hidden.png",
            "../Escape.png",
            "/Absolute.png",
            "sub/file.png",
            "slash\\file.png",
            "Trimmed.png ",
            " leading.png",
            "n\0ul.png",
            "line\n.png",
            "bidi\u{202e}.png",
            "Wrong.PNG",
            "Wrong.jpg",
        ] {
            assert!(
                matches!(f.propose().review_destination(name), Err(err) if err == NAME),
                "{name:?}"
            );
        }
        assert!(matches!(
            f.propose().review_destination(&format!("{}.png", "z".repeat(201))),
            Err(err) if err == NAME
        ));
        assert!(
            matches!(f.propose().review_destination("Original.png"), Err(err) if err == EXISTS)
        );
        assert_eq!(f.entries(), 1);

        let target = f.parent.join("Late.png");
        let reviewed = f.review("Late.png");
        let running = AtomicBool::new(false);
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        assert_eq!(f.entries(), 1);
        fs::write(&target, b"unrelated").unwrap();
        assert_eq!(stage.link_no_replace(&running).unwrap_err(), EXISTS);
        assert_eq!(fs::read(target).unwrap(), b"unrelated");

        let referent = f.parent.join("Missing.png");
        let link = f.parent.join("Link.png");
        symlink(&referent, &link).unwrap();
        fs::create_dir(f.parent.join("Directory.png")).unwrap();
        for name in ["Late.png", "Link.png", "Directory.png"] {
            assert!(matches!(f.propose().review_destination(name), Err(err) if err == EXISTS));
        }
        assert_eq!(fs::read_link(&link).unwrap(), referent);
        assert!(!referent.exists());
        assert_eq!(f.entries(), 4);
    }

    #[test]
    fn refuses_stale_source_modified_stage_or_prelink_cancellation() {
        let f = Fixture::new();
        let running = AtomicBool::new(false);
        let stopped = AtomicBool::new(true);
        assert_eq!(
            f.review("Canceled.png").apply(&stopped).unwrap_err(),
            STOPPED
        );
        let reviewed = f.review("Canceled while staging.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        assert_eq!(stage.link_no_replace(&stopped).unwrap_err(), STOPPED);
        assert_eq!(f.entries(), 1);

        let reviewed = f.review("Altered.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        stage.file.write_all_at(b"A", 0).unwrap();
        assert_eq!(stage.link_no_replace(&running).unwrap_err(), PRIVATE_STAGE);
        assert_eq!(f.entries(), 1);

        let reviewed = f.review("Stale.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        fs::rename(&f.source, f.parent.join("Moved original.png")).unwrap();
        fs::write(&f.source, &f.original).unwrap();
        assert_eq!(stage.link_no_replace(&running).unwrap_err(), CHANGED);
        assert_eq!(f.entries(), 2);
    }

    #[test]
    fn refuses_replaced_parent_and_group_writable_parent() {
        let f = Fixture::new();
        let running = AtomicBool::new(false);
        let reviewed = f.review("Insecure.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        fs::set_permissions(&f.parent, fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(stage.link_no_replace(&running).unwrap_err(), CHANGED);
        assert!(!reviewed.destination().exists());
        fs::set_permissions(&f.parent, fs::Permissions::from_mode(0o755)).unwrap();

        let reviewed = f.review("Stale folder.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        let moved = f.home.join("Moved Pictures");
        fs::rename(&f.parent, &moved).unwrap();
        fs::create_dir(&f.parent).unwrap();
        fs::write(&f.source, &f.original).unwrap();
        assert_eq!(stage.link_no_replace(&running).unwrap_err(), CHANGED);
        assert!(!reviewed.destination().exists());
        assert!(!moved.join("Stale folder.png").exists());
    }

    #[test]
    fn inherited_acl_does_not_grant_effective_access_to_other_accounts() {
        let f = Fixture::new();
        let parent = File::open(&f.parent).unwrap();
        let mut acl = 2u32.to_le_bytes().to_vec();
        // SAFETY: getegid takes no arguments.
        let gid = unsafe { libc::getegid() };
        for (tag, id) in [
            (1u16, u32::MAX),
            (4, u32::MAX),
            (8, gid),
            (16, u32::MAX),
            (32, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(7u16.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        // SAFETY: test-only, valid ACL buffer for the owned synthetic parent.
        let status = unsafe {
            libc::fsetxattr(
                parent.as_raw_fd(),
                c"system.posix_acl_default".as_ptr(),
                acl.as_ptr().cast(),
                acl.len(),
                0,
            )
        };
        if status != 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EOPNOTSUPP) {
                eprintln!("POSIX default ACL unsupported on this test mount");
                return;
            }
            panic!("test fixture could not set default ACL: {error}");
        }
        let destination = f.parent.join("Inherited.png");
        assert_eq!(
            f.review("Inherited.png")
                .apply(&AtomicBool::new(false))
                .unwrap(),
            CropSaveOutcome::Created(destination.clone()),
        );
        let file = File::open(destination).unwrap();
        assert_eq!(file.metadata().unwrap().mode() & 0o7777, 0o600);
        let mut data = [0u8; 128];
        // SAFETY: test-only read into a valid output buffer.
        let length = unsafe {
            libc::fgetxattr(
                file.as_raw_fd(),
                c"system.posix_acl_access".as_ptr(),
                data.as_mut_ptr().cast(),
                data.len(),
            )
        };
        assert!(length >= 4, "expected an inherited extended ACL");
        let perm = |tag: u16| {
            data[4..length as usize]
                .chunks_exact(8)
                .find(|entry| u16::from_le_bytes([entry[0], entry[1]]) == tag)
                .map(|entry| u16::from_le_bytes([entry[2], entry[3]]))
        };
        assert_eq!(perm(1), Some(6)); // owner
        assert_eq!(perm(8), Some(7)); // named group retains its inherited entry
        assert_eq!(perm(16), Some(0)); // effective ACL mask
        assert_eq!(perm(32), Some(0)); // other
    }

    #[test]
    fn checked_proc_descriptor_is_same_inode_and_never_replaces() {
        let f = Fixture::new();
        let running = AtomicBool::new(false);
        let reviewed = f.review("Taken.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        fs::write(reviewed.destination(), b"keep").unwrap();
        let (proc, number) = stage.proc_descriptor().unwrap();
        stage.revalidate(&running).unwrap();
        assert_eq!(
            stage
                .link_with(&proc, &number, libc::AT_SYMLINK_FOLLOW)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists,
        );
        assert_eq!(fs::read(reviewed.destination()).unwrap(), b"keep");

        let reviewed = f.review("Fallback.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        let (proc, number) = stage.proc_descriptor().unwrap();
        stage.revalidate(&running).unwrap();
        stage
            .link_with(&proc, &number, libc::AT_SYMLINK_FOLLOW)
            .unwrap();
        assert_eq!(
            stage.outcome(),
            CropSaveOutcome::Created(reviewed.destination().to_owned())
        );
        assert_eq!(
            fs::read(reviewed.destination()).unwrap(),
            reviewed.proposal.png
        );
    }

    #[test]
    fn postlink_parent_move_reports_uncertainty_without_cleanup() {
        let f = Fixture::new();
        let running = AtomicBool::new(false);
        let reviewed = f.review("Crop.png");
        let stage = StagedCrop::write(&reviewed, &running).unwrap();
        stage.link_no_replace(&running).unwrap();
        running.store(true, Ordering::Relaxed);
        let moved = f.home.join("Moved after publication");
        fs::rename(&f.parent, &moved).unwrap();
        fs::create_dir(&f.parent).unwrap();
        fs::write(reviewed.destination(), b"unrelated copy").unwrap();
        assert_eq!(stage.outcome(), CropSaveOutcome::MayExist);
        assert_eq!(
            fs::read(moved.join("Crop.png")).unwrap(),
            reviewed.proposal.png
        );
        assert_eq!(fs::read(reviewed.destination()).unwrap(), b"unrelated copy");
        assert_eq!(fs::read(moved.join("Original.png")).unwrap(), f.original);
    }
}
