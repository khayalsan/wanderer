//! Dormant Linux wrapper. Only analyzes an explicitly nominated checked
//! ordinary file; selecting or displaying a WAV does not call this reader.
use super::{MAX_WAV_BYTES, WaveError, Waveform, project};
use crate::{
    navigation::{Kind, Row},
    quick_preview::browse::{CHANGED, read_checked},
};
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MIN_WAV_BYTES: u64 = 46; // fixed header plus at least one mono PCM-16 frame

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    Ineligible,
    Unavailable,
    Unsupported,
    Malformed,
    Limit,
    Cancelled,
    Stale,
}

impl From<WaveError> for ReadError {
    fn from(error: WaveError) -> Self {
        match error {
            WaveError::Unsupported => Self::Unsupported,
            WaveError::Malformed => Self::Malformed,
            WaveError::Limit => Self::Limit,
            WaveError::Cancelled => Self::Cancelled,
        }
    }
}

/// Give this only the current pane's ordinary selected row and its explicitly
/// captured parent. These inputs nominate a file, not a UI or listing-time
/// identity proof. The caller must independently fence the modal/pane lifetime
/// before calling and revalidate it before publishing the returned summary.
///
/// Existing checked Linux read policy binds a held regular single-link file
/// and approved filesystem, then rechecks that held object and reopens the
/// exact visible pathname for identity comparison after all analysis. This
/// detects replacement after the first check, not an indistinguishable
/// replacement before the first open or arbitrary later filesystem changes.
/// Cancellation is cooperative; it cannot interrupt a blocked filesystem call.
pub fn read_wav_waveform(
    current_parent: &Path,
    row: &Row,
    cancel: &AtomicBool,
) -> Result<Waveform, ReadError> {
    read_with(current_parent, row, cancel, project_file)
}

fn nominated_size(parent: &Path, row: &Row) -> Result<usize, ReadError> {
    let name = OsStr::new(&row.name);
    if !parent.is_absolute()
        || parent.to_str().is_none()
        || parent.as_os_str().as_encoded_bytes().contains(&0)
        || parent
            .components()
            .any(|part| !matches!(part, Component::RootDir | Component::Normal(_)))
        || parent.components().collect::<PathBuf>().as_os_str() != parent.as_os_str()
        || row.kind != Kind::File
        || row.name.starts_with('.')
        || row.name.as_bytes().contains(&0)
        || row.path.file_name() != Some(name)
        || row.path.parent().map(Path::as_os_str) != Some(parent.as_os_str())
        || parent.join(name).as_os_str() != row.path.as_os_str()
        || !row
            .path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
        || row.modified.is_none()
    {
        return Err(ReadError::Ineligible);
    }
    let expected = row.size.ok_or(ReadError::Ineligible)?;
    if expected > MAX_WAV_BYTES as u64 {
        return Err(ReadError::Limit);
    }
    if expected < MIN_WAV_BYTES {
        // We did not open it; this length alone cannot identify malformed PCM.
        return Err(ReadError::Unsupported);
    }
    Ok(expected as usize)
}

fn read_with(
    current_parent: &Path,
    row: &Row,
    cancel: &AtomicBool,
    load: impl FnOnce(File, usize, &AtomicBool) -> Result<Waveform, ReadError>,
) -> Result<Waveform, ReadError> {
    check_cancel(cancel)?;
    let expected = nominated_size(current_parent, row)?;

    // Nest the typed result so the checked gate can preserve its own distinct
    // error while always running its original post-read stamp and exact rebind.
    // No input bytes or successful analysis escape before those checks.
    let result = read_checked(row, |_, file| {
        Ok(check_cancel(cancel).and_then(|()| load(file, expected, cancel)))
    });
    check_cancel(cancel)?;
    result.map_err(|message| match message.as_str() {
        CHANGED | "The file path changed" => ReadError::Stale,
        _ => ReadError::Unavailable,
    })?
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), ReadError> {
    if cancel.load(Ordering::Relaxed) {
        Err(ReadError::Cancelled)
    } else {
        Ok(())
    }
}

fn read_chunk(
    input: &mut impl Read,
    buffer: &mut [u8],
    cancel: &AtomicBool,
) -> Result<usize, ReadError> {
    loop {
        check_cancel(cancel)?;
        let result = input.read(buffer);
        check_cancel(cancel)?;
        match result {
            Ok(read) => return Ok(read),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(ReadError::Unavailable),
        }
    }
}

fn project_file(
    mut input: impl Read,
    expected: usize,
    cancel: &AtomicBool,
) -> Result<Waveform, ReadError> {
    check_cancel(cancel)?;
    if expected > MAX_WAV_BYTES {
        return Err(ReadError::Limit);
    }
    if expected < MIN_WAV_BYTES as usize {
        return Err(ReadError::Unsupported);
    }
    let mut exact = Vec::new();
    exact
        .try_reserve_exact(expected)
        .map_err(|_| ReadError::Unavailable)?;
    exact.resize(expected, 0);
    for mut remaining in exact.chunks_mut(16 * 1024) {
        while !remaining.is_empty() {
            let count = read_chunk(&mut input, remaining, cancel)?;
            if count == 0 {
                return Err(ReadError::Stale);
            }
            remaining = &mut remaining[count..];
        }
    }
    // Probe precisely one extra byte after the observed size. That byte is
    // never considered audio data. Growth at any size is a stale read.
    if read_chunk(&mut input, &mut [0; 1], cancel)? != 0 {
        return Err(ReadError::Stale);
    }
    project(&exact, cancel).map_err(ReadError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_preview::{browse::stamp, wav_waveform::Envelope};
    use std::{
        cell::Cell,
        fs::{self, FileTimes},
        io::Cursor,
        os::unix::fs::symlink,
        time::UNIX_EPOCH,
    };

    const PCM: &[u8] =
        b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x04\0\0\0\xf4\xff\xeb\0";

    fn row(path: &Path) -> Row {
        let info = path.metadata().unwrap();
        Row {
            path: path.into(),
            name: path.file_name().unwrap().to_str().unwrap().into(),
            kind: Kind::File,
            size: Some(info.len()),
            modified: Some(
                info.modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
        }
    }

    fn no_payload(_: File, _: usize, _: &AtomicBool) -> Result<Waveform, ReadError> {
        panic!("an unadmitted file reached the payload")
    }

    #[test]
    fn exact_direct_child_projects_one_checked_mono_read_without_changing_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let path = parent.join("clip.WAV");
        fs::write(&path, PCM).unwrap();
        let nominated = row(&path);
        let before = stamp(&File::open(&path).unwrap()).unwrap();
        let loads = Cell::new(0);
        let out = read_with(
            &parent,
            &nominated,
            &AtomicBool::new(false),
            |file, expected, flag| {
                loads.set(loads.get() + 1);
                assert_eq!(expected, PCM.len());
                project_file(file, expected, flag)
            },
        )
        .unwrap();
        assert_eq!(loads.get(), 1);
        assert_eq!(
            (out.channels(), out.frames(), out.sample_rate_hz()),
            (1, 2, 8_000)
        );
        assert_eq!(
            out.channel_envelope(0).unwrap(),
            [
                Envelope { min: -12, max: -12 },
                Envelope { min: 235, max: 235 },
            ]
        );
        assert!(before == stamp(&File::open(&path).unwrap()).unwrap());
        assert_eq!(fs::read(path).unwrap(), PCM);
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
    }

    #[test]
    fn wrong_parent_alias_metadata_hidden_oversize_and_precancel_do_not_load_payload() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let path = parent.join("one.wav");
        fs::write(&path, PCM).unwrap();
        let exact = row(&path);
        let flag = AtomicBool::new(false);
        let run = |parent: &Path, row: &Row| read_with(parent, row, &flag, no_payload);
        assert_eq!(
            run(&parent.join("nested"), &exact),
            Err(ReadError::Ineligible)
        );
        assert_eq!(run(&parent.join("."), &exact), Err(ReadError::Ineligible));
        let mut bad = exact.clone();
        bad.path = PathBuf::from(format!("{}//one.wav", parent.display()));
        assert_eq!(run(&parent, &bad), Err(ReadError::Ineligible));
        bad = exact.clone();
        bad.name = "mismatch.wav".into();
        assert_eq!(run(&parent, &bad), Err(ReadError::Ineligible));
        bad = exact.clone();
        bad.modified = None;
        assert_eq!(run(&parent, &bad), Err(ReadError::Ineligible));
        bad = exact.clone();
        bad.size = None;
        assert_eq!(run(&parent, &bad), Err(ReadError::Ineligible));
        let oversized = parent.join("oversized.wav");
        File::create(&oversized)
            .unwrap()
            .set_len(MAX_WAV_BYTES as u64 + 1)
            .unwrap();
        assert_eq!(run(&parent, &row(&oversized)), Err(ReadError::Limit));
        let short = parent.join("tiny.wav");
        fs::write(&short, &PCM[..MIN_WAV_BYTES as usize - 1]).unwrap();
        assert_eq!(run(&parent, &row(&short)), Err(ReadError::Unsupported));
        let hidden = parent.join(".one.wav");
        fs::write(&hidden, PCM).unwrap();
        assert_eq!(run(&parent, &row(&hidden)), Err(ReadError::Ineligible));
        flag.store(true, Ordering::Relaxed);
        assert_eq!(run(&parent, &exact), Err(ReadError::Cancelled));
    }

    #[test]
    fn checked_policy_refuses_links_or_listing_mismatch_before_the_payload() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let source = parent.join("source.wav");
        fs::write(&source, PCM).unwrap();
        let mut mismatched = row(&source);
        mismatched.size = Some(PCM.len() as u64 + 1);
        let flag = AtomicBool::new(false);
        assert_eq!(
            read_with(&parent, &mismatched, &flag, no_payload),
            Err(ReadError::Stale)
        );
        let link = parent.join("sym.wav");
        symlink(&source, &link).unwrap();
        assert_eq!(
            read_with(&parent, &row(&link), &flag, no_payload),
            Err(ReadError::Unavailable)
        );
        let hard = parent.join("hard.wav");
        fs::hard_link(&source, &hard).unwrap();
        assert_eq!(
            read_with(&parent, &row(&hard), &flag, no_payload),
            Err(ReadError::Unavailable)
        );
    }

    #[test]
    fn stable_checked_files_distinguish_unsupported_from_malformed() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let path = parent.join("clip.wav");
        let flag = AtomicBool::new(false);
        let mut input = PCM.to_vec();
        input[20] = 3; // outside the integer PCM profile
        fs::write(&path, &input).unwrap();
        assert_eq!(
            read_wav_waveform(&parent, &row(&path), &flag),
            Err(ReadError::Unsupported)
        );
        input[20] = 1;
        input[32] = 1; // invalid frame alignment in the recognized profile
        fs::write(&path, input).unwrap();
        assert_eq!(
            read_wav_waveform(&parent, &row(&path), &flag),
            Err(ReadError::Malformed)
        );
    }

    #[test]
    fn exact_rebind_rejects_identical_bytes_and_time_even_if_held_stamp_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let parent = root.join("Current");
        let replacement = root.join("Replacement");
        let moved = root.join("Moved");
        fs::create_dir(&parent).unwrap();
        fs::create_dir(&replacement).unwrap();
        let path = parent.join("clip.wav");
        let other = replacement.join("clip.wav");
        fs::write(&path, PCM).unwrap();
        fs::write(&other, PCM).unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        File::open(&other)
            .unwrap()
            .set_times(FileTimes::new().set_modified(before))
            .unwrap();
        let flag = AtomicBool::new(false);
        let result = read_with(&parent, &row(&path), &flag, |file, expected, cancel| {
            let initial = stamp(&file).unwrap();
            let projected = project_file(&file, expected, cancel)?;
            assert_eq!(projected.frames(), 2);
            // Swap ancestor spellings so the original held file itself has
            // neither changed content nor been renamed or unlinked.
            fs::rename(&parent, &moved).unwrap();
            fs::rename(&replacement, &parent).unwrap();
            assert!(
                stamp(&file).unwrap() == initial,
                "the final rebind, not the held check, must detect this"
            );
            assert_eq!(path.metadata().unwrap().modified().unwrap(), before);
            Ok(projected)
        });
        assert_eq!(result, Err(ReadError::Stale));
        assert_eq!(fs::read(path).unwrap(), PCM);
        assert_eq!(fs::read(moved.join("clip.wav")).unwrap(), PCM);
    }

    #[test]
    fn read_is_exact_and_probes_one_byte_only_and_late_cancel_discards_a_result() {
        let flag = AtomicBool::new(false);
        let mut extra = PCM.to_vec();
        extra.extend_from_slice(&[3, 4, 5]);
        let mut stream = Cursor::new(extra);
        assert_eq!(
            project_file(&mut stream, PCM.len(), &flag),
            Err(ReadError::Stale)
        );
        assert_eq!(stream.position(), PCM.len() as u64 + 1);
        let mut short = Cursor::new(&PCM[..PCM.len() - 1]);
        assert_eq!(
            project_file(&mut short, PCM.len(), &flag),
            Err(ReadError::Stale)
        );
        assert_eq!(short.position(), PCM.len() as u64 - 1);
        let mut stable = Cursor::new(PCM);
        assert!(project_file(&mut stable, PCM.len(), &flag).is_ok());
        assert_eq!(stable.position(), PCM.len() as u64);

        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let path = parent.join("late.wav");
        fs::write(&path, PCM).unwrap();
        let out = read_with(&parent, &row(&path), &flag, |file, expected, cancel| {
            let projected = project_file(file, expected, cancel)?;
            cancel.store(true, Ordering::Relaxed);
            Ok(projected)
        });
        assert_eq!(out, Err(ReadError::Cancelled));
    }
}
