//! Deliberate Copy/Move requests with pane-scoped completion tickets.
use crate::{
    navigation::{Kind, Location, Row},
    panes::PaneId,
};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Copy,
    Move,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Choose,
    Ready,
    Working,
    Succeeded { action: Action, path: PathBuf },
    Conflict,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Request {
    pub pane: PaneId,
    pub revision: u64,
    pub action: Action,
    pub home: PathBuf,
    pub source: PathBuf,
    pub folder: PathBuf,
    pub name: String,
}

/// One reviewed possible leaf for Copy back to the source's checked folder.
/// Listing metadata does not guarantee availability or hold a filesystem ID.
#[cfg(target_os = "linux")]
pub struct NumberedDuplicate {
    pane: PaneId,
    source: PathBuf,
    folder: PathBuf,
    name: String,
}

#[cfg(target_os = "linux")]
fn safe_duplicate_leaf(name: &str) -> bool {
    const MAX_LEAF_BYTES: usize = 255;
    !name.is_empty()
        && name.len() <= MAX_LEAF_BYTES
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && Path::new(name).file_name() == Some(std::ffi::OsStr::new(name))
}

#[cfg(target_os = "linux")]
impl NumberedDuplicate {
    pub fn from_snapshot(pane: PaneId, folder: &Location, source: &Row) -> Option<Self> {
        Self::proposal(pane, folder, source, false)
    }

    /// Dedicated Duplicate offers the usual copy name when it appears free.
    /// The same checked worker still has the last word on every exact leaf.
    pub fn for_duplicate(pane: PaneId, folder: &Location, source: &Row) -> Option<Self> {
        Self::proposal(pane, folder, source, true)
    }

    fn proposal(
        pane: PaneId,
        folder: &Location,
        source: &Row,
        plain_allowed: bool,
    ) -> Option<Self> {
        use std::{collections::HashSet, ffi::OsStr};

        const MAX_ROWS: usize = 16_384;
        const MAX_SUFFIX: u8 = 100;
        if folder.rows.len() > MAX_ROWS
            || source.kind != Kind::File
            || source.path.parent() != Some(folder.path.as_path())
            || source.path.file_name() != Some(OsStr::new(&source.name))
            || !safe_duplicate_leaf(&source.name)
            || !folder.rows.iter().any(|row| std::ptr::eq(row, source))
        {
            return None;
        }
        let stem = source.path.file_stem()?.to_str()?;
        let suffix = source.path.extension().and_then(OsStr::to_str);
        let leaf = |number: u8| {
            let copy = if number == 1 {
                format!("{stem} copy")
            } else {
                format!("{stem} copy {number}")
            };
            match suffix {
                Some(extension) => format!("{copy}.{extension}"),
                None => copy,
            }
        };
        let occupied: HashSet<&str> = folder.rows.iter().map(|row| row.name.as_str()).collect();
        let first = leaf(1);
        if !safe_duplicate_leaf(&first) {
            return None;
        }
        let name = if occupied.contains(first.as_str()) {
            (2..=MAX_SUFFIX)
                .map(leaf)
                .take_while(|name| safe_duplicate_leaf(name))
                .find(|name| !occupied.contains(name.as_str()))?
        } else if plain_allowed {
            first
        } else {
            return None;
        };
        Some(Self {
            pane,
            source: source.path.clone(),
            folder: folder.path.clone(),
            name,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn matches_draft(&self, draft: &Draft) -> bool {
        draft.pane == self.pane
            && draft.source() == Some(self.source.as_path())
            && draft.folder() == Some(self.folder.as_path())
    }
}

pub struct Draft {
    pane: PaneId,
    revision: u64,
    source: Option<PathBuf>,
    folder: Option<PathBuf>,
    name: Option<String>,
    status: Status,
    #[cfg(target_os = "linux")]
    numbered_duplicate: bool,
}

impl Draft {
    pub fn new(pane: PaneId) -> Self {
        Self {
            pane,
            revision: 1,
            source: None,
            folder: None,
            name: None,
            status: Status::Choose,
            #[cfg(target_os = "linux")]
            numbered_duplicate: false,
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }
    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn replace_pane(&mut self, pane: PaneId) {
        self.bump();
        self.pane = pane;
        self.source = None;
        self.folder = None;
        self.name = None;
        #[cfg(target_os = "linux")]
        {
            self.numbered_duplicate = false;
        }
        self.status = Status::Choose;
    }

    pub fn choose_file(&mut self, row: &Row) -> Result<(), String> {
        if self.status == Status::Working {
            return Err("An action is already running".into());
        }
        if row.kind != Kind::File {
            return Err("Choose a regular file".into());
        }
        row.path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("File name is unavailable")?;
        self.bump();
        self.source = Some(row.path.clone());
        self.name = None;
        #[cfg(target_os = "linux")]
        {
            self.numbered_duplicate = false;
        }
        self.update_ready();
        Ok(())
    }

    pub fn choose_folder(&mut self, location: &Location) {
        if self.status == Status::Working {
            return;
        }
        self.bump();
        #[cfg(target_os = "linux")]
        if self.numbered_duplicate {
            self.name = None;
            self.numbered_duplicate = false;
        }
        self.folder = Some(location.path.clone());
        self.update_ready();
    }

    pub fn choose_name(&mut self, name: String) -> Result<(), String> {
        if self.status == Status::Working {
            return Err("An action is already running".into());
        }
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.chars().any(char::is_control)
            || Path::new(&name).components().count() != 1
            || !matches!(
                Path::new(&name).components().next(),
                Some(Component::Normal(_))
            )
        {
            return Err("Choose a single file name".into());
        }
        self.bump();
        self.name = Some(name);
        #[cfg(target_os = "linux")]
        {
            self.numbered_duplicate = false;
        }
        self.update_ready();
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub fn choose_numbered_duplicate(&mut self, proposal: &NumberedDuplicate) -> bool {
        if !proposal.matches_draft(self) || self.choose_name(proposal.name.clone()).is_err() {
            return false;
        }
        self.numbered_duplicate = true;
        true
    }

    #[cfg(target_os = "linux")]
    pub fn is_numbered_duplicate(&self) -> bool {
        self.numbered_duplicate
    }

    #[cfg(target_os = "linux")]
    pub fn refuse_stale_numbered_duplicate(&mut self) {
        if self.numbered_duplicate && self.status != Status::Working {
            self.bump();
            self.numbered_duplicate = false;
            self.name = None;
            self.status = Status::Failed(
                "The folder or selection changed. Open Copy / Move again to review this copy."
                    .into(),
            );
        }
    }

    /// Only a deliberate Copy or Move action should call begin.
    pub fn begin(&mut self, action: Action, home: &Path) -> Result<Request, String> {
        if self.status == Status::Working {
            return Err("An action is already running".into());
        }
        let source = self.source.clone().ok_or("Choose a regular file")?;
        let folder = self.folder.clone().ok_or("Choose a destination folder")?;
        let name = self.name.clone().ok_or("Choose a file name")?;
        #[cfg(target_os = "linux")]
        if self.numbered_duplicate
            && (action != Action::Copy || source.parent() != Some(folder.as_path()))
        {
            return Err("A numbered duplicate can only be copied in its source folder".into());
        }
        self.status = Status::Working;
        Ok(Request {
            pane: self.pane,
            revision: self.revision,
            action,
            home: home.to_path_buf(),
            source,
            folder,
            name,
        })
    }

    /// Returns false for an old request or pane. The caller may independently
    /// refresh its old destination, but must not update this fresh draft.
    pub fn finish(&mut self, request: &Request, result: &Result<PathBuf, String>) -> bool {
        if request.pane != self.pane
            || request.revision != self.revision
            || self.status != Status::Working
        {
            return false;
        }
        #[cfg(target_os = "linux")]
        if self.numbered_duplicate {
            self.numbered_duplicate = false;
            self.name = None;
        }
        self.status = match result {
            Ok(path) => Status::Succeeded {
                action: request.action,
                path: path.clone(),
            },
            Err(error)
                if matches!(
                    error.as_str(),
                    "A file or folder with that name already exists"
                        | "A file with that name already exists"
                ) =>
            {
                Status::Conflict
            }
            Err(error) => Status::Failed(error.clone()),
        };
        true
    }

    fn bump(&mut self) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("action revisions exhausted");
    }
    fn update_ready(&mut self) {
        self.status = if self.source.is_some() && self.folder.is_some() && self.name.is_some() {
            Status::Ready
        } else {
            Status::Choose
        };
    }
}

pub fn execute(request: &Request) -> Result<PathBuf, String> {
    match request.action {
        Action::Copy => crate::copy_core::copy_file_no_replace(
            &request.home,
            &request.source,
            &request.folder,
            &request.name,
        ),
        Action::Move => crate::move_core::move_file_no_replace(
            &request.home,
            &request.source,
            &request.folder,
            &request.name,
        ),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    fn setup() -> (tempfile::TempDir, Location, Location) {
        let home = tempfile::tempdir().unwrap();
        let from = home.path().join("From");
        let to = home.path().join("To");
        fs::create_dir(&from).unwrap();
        fs::create_dir(&to).unwrap();
        fs::write(from.join("memo.txt"), b"synthetic bytes").unwrap();
        let from = crate::navigation::read_location(home.path(), &from).unwrap();
        let to = crate::navigation::read_location(home.path(), &to).unwrap();
        (home, from, to)
    }

    fn snapshot_with_occupied_copy(from: &mut Location) {
        for name in ["memo copy.txt", "memo copy 2.txt"] {
            from.rows.push(Row {
                name: name.into(),
                path: from.path.join(name),
                // Any listed kind occupies the leaf.
                kind: Kind::Folder,
                size: None,
                modified: None,
            });
        }
    }

    #[test]
    fn dedicated_duplicate_candidate_uses_the_exact_plain_or_numbered_leaf() {
        let (_, mut from, _) = setup();
        assert!(
            NumberedDuplicate::for_duplicate(PaneId::Primary, &from, &from.rows[0].clone())
                .is_none()
        );
        assert_eq!(
            NumberedDuplicate::for_duplicate(PaneId::Primary, &from, &from.rows[0])
                .unwrap()
                .name(),
            "memo copy.txt"
        );
        assert!(NumberedDuplicate::from_snapshot(PaneId::Primary, &from, &from.rows[0]).is_none());
        snapshot_with_occupied_copy(&mut from);
        for number in 3..=100 {
            let offer =
                NumberedDuplicate::for_duplicate(PaneId::Primary, &from, &from.rows[0]).unwrap();
            assert_eq!(offer.name(), format!("memo copy {number}.txt"));
            let mut occupied = from.rows[1].clone();
            occupied.name = offer.name().into();
            occupied.path = from.path.join(&occupied.name);
            from.rows.push(occupied);
        }
        assert!(NumberedDuplicate::for_duplicate(PaneId::Primary, &from, &from.rows[0]).is_none());
    }

    #[test]
    fn numbered_duplicate_nomination_is_pure_exact_and_bounded() {
        let (_, mut from, _) = setup();
        assert!(NumberedDuplicate::from_snapshot(PaneId::Primary, &from, &from.rows[0]).is_none());
        snapshot_with_occupied_copy(&mut from);
        let source = &from.rows[0];
        // Same values do not substitute for the exact committed singleton.
        assert!(
            NumberedDuplicate::from_snapshot(PaneId::Primary, &from, &source.clone()).is_none()
        );
        assert_eq!(
            NumberedDuplicate::from_snapshot(PaneId::Primary, &from, source)
                .unwrap()
                .name(),
            "memo copy 3.txt"
        );
        for number in 3..=100 {
            let mut occupied = from.rows[1].clone();
            occupied.name = format!("memo copy {number}.txt");
            occupied.path = from.path.join(&occupied.name);
            from.rows.push(occupied);
        }
        assert!(NumberedDuplicate::from_snapshot(PaneId::Primary, &from, &from.rows[0]).is_none());

        let ordinary = from.rows[1].clone();
        from.rows.resize(16_385, ordinary);
        assert!(NumberedDuplicate::from_snapshot(PaneId::Primary, &from, &from.rows[0]).is_none());
        from.rows.truncate(3);
        let oversized = format!("{}.txt", "a".repeat(247));
        from.rows[0].name = oversized.clone();
        from.rows[0].path = from.path.join(&oversized);
        from.rows[1].name = format!("{} copy.txt", "a".repeat(247));
        assert!(NumberedDuplicate::from_snapshot(PaneId::Primary, &from, &from.rows[0]).is_none());

        for bad in [
            "memo.txt/",
            "memo.txt/.",
            "nested/memo.txt",
            "nested\\memo.txt",
            ".memo.txt",
            "memo.txt ",
            "memo.txt.",
            "memo\x00.txt",
        ] {
            assert!(!safe_duplicate_leaf(bad));
        }
        assert!(safe_duplicate_leaf("memo copy 3.txt"));
    }

    #[test]
    fn reviewed_numbered_duplicate_is_copy_only_consumed_and_never_retries() {
        let (home, mut from, to) = setup();
        fs::write(from.path.join("memo copy.txt"), b"keep first").unwrap();
        fs::write(from.path.join("memo copy 2.txt"), b"keep second").unwrap();
        from = crate::navigation::read_location(home.path(), &from.path).unwrap();
        let source = from.rows.iter().find(|row| row.name == "memo.txt").unwrap();
        let proposal = NumberedDuplicate::from_snapshot(PaneId::Primary, &from, source).unwrap();
        let late = from.path.join(proposal.name());
        let later = from.path.join("memo copy 4.txt");

        let mut draft = Draft::new(PaneId::Primary);
        draft.choose_file(source).unwrap();
        draft.choose_folder(&to);
        assert!(!draft.choose_numbered_duplicate(&proposal));
        draft.choose_folder(&from);
        assert!(draft.choose_numbered_duplicate(&proposal));
        assert!(draft.begin(Action::Move, home.path()).is_err());
        draft.choose_folder(&to);
        assert!(!draft.is_numbered_duplicate());
        assert!(draft.begin(Action::Copy, home.path()).is_err());
        draft.choose_folder(&from);
        assert!(draft.choose_numbered_duplicate(&proposal));
        assert!(!late.exists());
        let request = draft.begin(Action::Copy, home.path()).unwrap();
        assert_eq!(request.name, "memo copy 3.txt");
        fs::write(&late, b"late sentinel").unwrap();
        let outcome = execute(&request);
        assert!(draft.finish(&request, &outcome));
        assert_eq!(draft.status(), &Status::Conflict);
        assert!(draft.begin(Action::Copy, home.path()).is_err());
        assert_eq!(fs::read(&late).unwrap(), b"late sentinel");
        assert!(!later.exists());

        fs::remove_file(&late).unwrap();
        let mut clean_draft = Draft::new(PaneId::Primary);
        clean_draft.choose_file(source).unwrap();
        clean_draft.choose_folder(&from);
        assert!(clean_draft.choose_numbered_duplicate(&proposal));
        let request = clean_draft.begin(Action::Copy, home.path()).unwrap();
        let outcome = execute(&request);
        assert!(clean_draft.finish(&request, &outcome));
        assert_eq!(outcome.unwrap(), late);
        assert_eq!(fs::read(&late).unwrap(), b"synthetic bytes");
        assert_eq!(fs::read(&source.path).unwrap(), b"synthetic bytes");
        assert_eq!(
            fs::read(from.path.join("memo copy.txt")).unwrap(),
            b"keep first"
        );
        assert_eq!(
            fs::read(from.path.join("memo copy 2.txt")).unwrap(),
            b"keep second"
        );
        assert!(clean_draft.begin(Action::Copy, home.path()).is_err());
    }

    #[test]
    fn deliberate_copy_and_move_use_checked_entry_points() {
        let (home, from, to) = setup();
        let file = from.rows.iter().find(|row| row.name == "memo.txt").unwrap();
        let mut draft = Draft::new(PaneId::Primary);
        assert_eq!(
            draft.begin(Action::Copy, home.path()).unwrap_err(),
            "Choose a regular file"
        );
        draft.choose_file(file).unwrap();
        draft.choose_folder(&to);
        assert_eq!(
            draft.begin(Action::Copy, home.path()).unwrap_err(),
            "Choose a file name"
        );
        draft.choose_name("memo.txt".into()).unwrap();
        assert!(!to.path.join("memo.txt").exists());
        let request = draft.begin(Action::Copy, home.path()).unwrap();
        let outcome = execute(&request);
        assert!(draft.finish(&request, &outcome));
        assert_eq!(
            fs::read(to.path.join("memo.txt")).unwrap(),
            b"synthetic bytes"
        );
        assert_eq!(fs::read(&file.path).unwrap(), b"synthetic bytes");

        draft.choose_name("moved.txt".into()).unwrap();
        let request = draft.begin(Action::Move, home.path()).unwrap();
        let outcome = execute(&request);
        assert!(draft.finish(&request, &outcome));
        assert!(!file.path.exists());
        assert_eq!(
            fs::read(to.path.join("moved.txt")).unwrap(),
            b"synthetic bytes"
        );
    }

    #[test]
    fn conflict_never_offers_or_performs_overwrite() {
        let (home, from, to) = setup();
        let file = from.rows.iter().find(|row| row.name == "memo.txt").unwrap();
        fs::write(to.path.join("memo.txt"), b"keep me").unwrap();
        let mut draft = Draft::new(PaneId::Primary);
        draft.choose_file(file).unwrap();
        draft.choose_folder(&to);
        draft.choose_name("memo.txt".into()).unwrap();
        let request = draft.begin(Action::Move, home.path()).unwrap();
        let outcome = execute(&request);
        assert!(draft.finish(&request, &outcome));
        assert_eq!(draft.status(), &Status::Conflict);
        assert_eq!(fs::read(&file.path).unwrap(), b"synthetic bytes");
        assert_eq!(fs::read(to.path.join("memo.txt")).unwrap(), b"keep me");
    }

    #[test]
    fn stale_completion_cannot_replace_a_new_request_or_pane() {
        let (home, from, to) = setup();
        let file = from.rows.iter().find(|row| row.name == "memo.txt").unwrap();
        let mut draft = Draft::new(PaneId::Primary);
        draft.choose_file(file).unwrap();
        draft.choose_folder(&to);
        draft.choose_name("memo.txt".into()).unwrap();
        let old = draft.begin(Action::Copy, home.path()).unwrap();
        assert!(draft.choose_name("blocked.txt".into()).is_err());
        assert!(draft.choose_file(file).is_err());
        draft.choose_folder(&from);
        assert_eq!(draft.folder(), Some(to.path.as_path()));
        assert!(draft.begin(Action::Move, home.path()).is_err());
        draft.replace_pane(PaneId::Primary);
        draft.choose_file(file).unwrap();
        draft.choose_folder(&to);
        draft.choose_name("fresh.txt".into()).unwrap();
        assert!(!draft.finish(&old, &Ok(to.path.join("memo.txt"))));
        assert_eq!(draft.status(), &Status::Ready);
        let second = draft.begin(Action::Copy, home.path()).unwrap();
        draft.replace_pane(PaneId::Split(1));
        assert!(!draft.finish(&second, &Err("old failure".into())));
        assert_eq!(draft.status(), &Status::Choose);
        assert!(draft.source().is_none());
    }
}
