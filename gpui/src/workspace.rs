use crate::navigation::Location;
use std::path::PathBuf;
use std::sync::Arc;

pub type TabId = u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent {
    Open,
    Back,
    Forward,
    Refresh,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub path: PathBuf,
    pub tab: TabId,
    revision: u64,
    intent: Intent,
}

impl Request {
    pub fn intent(&self) -> Intent {
        self.intent
    }
}

pub struct Tab {
    pub id: TabId,
    pub location: Option<Arc<Location>>,
    pub chosen: Option<PathBuf>,
    pub error: Option<String>,
    pub pending: bool,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    revision: u64,
}

impl Tab {
    fn new(id: TabId) -> Self {
        Self {
            id,
            location: None,
            chosen: None,
            error: None,
            pending: false,
            back: Vec::new(),
            forward: Vec::new(),
            revision: 0,
        }
    }
    pub fn back(&self) -> Option<PathBuf> {
        self.back.last().cloned()
    }
    pub fn forward(&self) -> Option<PathBuf> {
        self.forward.last().cloned()
    }
}

pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: TabId,
    next_id: TabId,
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            tabs: vec![Tab::new(1)],
            active: 1,
            next_id: 2,
        }
    }
    pub fn tab(&self) -> &Tab {
        self.tabs
            .iter()
            .find(|tab| tab.id == self.active)
            .expect("active tab")
    }
    pub fn tab_mut(&mut self) -> &mut Tab {
        self.tabs
            .iter_mut()
            .find(|tab| tab.id == self.active)
            .expect("active tab")
    }
    pub fn activate(&mut self, id: TabId) {
        if self.tabs.iter().any(|tab| tab.id == id) {
            self.active = id;
        }
    }
    pub fn open_tab(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::new(id));
        self.active = id;
    }
    pub fn close_tab(&mut self, id: TabId) {
        if self.tabs.len() == 1 {
            return;
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
            self.tabs.remove(index);
            if self.active == id {
                self.active = self.tabs[index.saturating_sub(1)].id;
            }
        }
    }
    pub fn begin(&mut self, path: PathBuf, intent: Intent) -> Request {
        let tab = self.tab_mut();
        tab.revision += 1;
        tab.pending = true;
        tab.error = None;
        Request {
            path,
            tab: tab.id,
            revision: tab.revision,
            intent,
        }
    }
    /// A late read can update only its still-open tab and only if the request
    /// remains current. Failed reads leave committed location/history alone.
    pub fn finish(&mut self, request: Request, response: Result<Location, String>) -> bool {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|tab| tab.id == request.tab && tab.revision == request.revision && tab.pending)
        else {
            return false;
        };
        tab.pending = false;
        let location = match response {
            Ok(value) => value,
            Err(message) => {
                tab.error = Some(message);
                return true;
            }
        };
        if let Some(previous) = tab
            .location
            .as_ref()
            .filter(|previous| previous.path != location.path)
        {
            match request.intent {
                Intent::Open => {
                    tab.back.push(previous.path.clone());
                    tab.forward.clear();
                }
                Intent::Back => {
                    tab.back.pop();
                    tab.forward.push(previous.path.clone());
                }
                Intent::Forward => {
                    tab.forward.pop();
                    tab.back.push(previous.path.clone());
                }
                Intent::Refresh => {}
            }
            tab.chosen = None;
        } else if tab
            .chosen
            .as_ref()
            .is_some_and(|chosen| !location.rows.iter().any(|row| &row.path == chosen))
        {
            tab.chosen = None;
        }
        tab.location = Some(Arc::new(location));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn location(path: &str) -> Location {
        Location {
            name: path.into(),
            path: path.into(),
            parent: None,
            crumbs: vec![],
            rows: vec![],
        }
    }
    #[test]
    fn stale_reads_do_not_commit() {
        let mut w = Workspace::new();
        let old = w.begin("old".into(), Intent::Open);
        let latest = w.begin("new".into(), Intent::Open);
        assert!(!w.finish(old, Ok(location("old"))));
        assert!(w.finish(latest, Ok(location("new"))));
        assert_eq!(
            w.tab().location.as_ref().unwrap().path,
            PathBuf::from("new")
        );
    }
    #[test]
    fn closed_tab_cannot_be_resurrected_and_failed_reads_keep_history() {
        let mut w = Workspace::new();
        let first = w.begin("a".into(), Intent::Open);
        w.finish(first, Ok(location("a")));
        let next = w.begin("b".into(), Intent::Open);
        w.finish(next, Ok(location("b")));
        let back = w.begin("a".into(), Intent::Back);
        assert!(w.finish(back, Err("missing".into())));
        assert_eq!(w.tab().back(), Some("a".into()));
        let retry = w.begin("a".into(), Intent::Back);
        assert!(w.finish(retry, Ok(location("a"))));
        assert_eq!(w.tab().forward(), Some("b".into()));
        w.open_tab();
        let pending = w.begin("c".into(), Intent::Open);
        w.close_tab(pending.tab);
        assert!(!w.finish(pending, Ok(location("c"))));
        assert_eq!(w.tab().location.as_ref().unwrap().path, PathBuf::from("a"));
    }
    #[test]
    fn background_tab_never_replaces_the_active_location() {
        let mut w = Workspace::new();
        let background = w.begin("background".into(), Intent::Open);
        w.open_tab();
        let current = w.begin("current".into(), Intent::Open);
        w.finish(current, Ok(location("current")));
        assert!(w.finish(background, Ok(location("background"))));
        assert_eq!(
            w.tab().location.as_ref().unwrap().path,
            PathBuf::from("current")
        );
    }
}
