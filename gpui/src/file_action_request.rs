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

pub struct Draft {
    pane: PaneId,
    revision: u64,
    source: Option<PathBuf>,
    folder: Option<PathBuf>,
    name: Option<String>,
    status: Status,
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
        self.update_ready();
        Ok(())
    }

    pub fn choose_folder(&mut self, location: &Location) {
        if self.status == Status::Working {
            return;
        }
        self.bump();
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
        self.update_ready();
        Ok(())
    }

    /// Only a deliberate Copy or Move action should call begin.
    pub fn begin(&mut self, action: Action, home: &Path) -> Result<Request, String> {
        if self.status == Status::Working {
            return Err("An action is already running".into());
        }
        let source = self.source.clone().ok_or("Choose a regular file")?;
        let folder = self.folder.clone().ok_or("Choose a destination folder")?;
        let name = self.name.clone().ok_or("Choose a file name")?;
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
