//! Rebuild terminal geometry, never process state or input. Only resume
//! bookmarks whose full non-secret definition still matches the saved one.
use super::*;
use crate::bookmarks::Book;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_TABS: usize = 32;
const MAX_SESSIONS: usize = 64;
type Reference = [u8; 32];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    active: usize,
    tabs: Vec<SavedTab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedTab {
    focused: usize,
    tree: Tree,
    panes: Vec<Option<Reference>>,
}

impl Snapshot {
    pub(crate) fn valid(&self) -> bool {
        self.active < self.tabs.len()
            && self.tabs.len() <= MAX_TABS
            && self.tabs.iter().map(|tab| tab.panes.len()).sum::<usize>() <= MAX_SESSIONS
            && self.tabs.iter().all(|tab| {
                tab.focused < tab.panes.len()
                    && tab.panes.len() <= MAX_PANES
                    && tab.panes.len() == tab.tree.count()
                    && tab.tree.valid()
            })
    }
}

pub(super) fn reference(item: &Bookmark) -> Option<Reference> {
    Some(Sha256::digest(serde_json::to_vec(item).ok()?).into())
}

fn lookup(id: Reference) -> Option<Bookmark> {
    let root = preferences::root().ok()?;
    let _lock = crate::profile::shared(&root).ok()?;
    let book = Book::open(root.join("bookmarks.json")).ok()?;
    book.items()
        .iter()
        .find(|item| reference(item) == Some(id))
        .cloned()
}

impl Workspace {
    pub(super) fn save_session(&self, cx: &gpui::App) {
        let mut settings = preferences::current();
        if !settings.restore_session || preferences::pending_layout() {
            return;
        }
        let mut snapshot = Snapshot {
            active: 0,
            tabs: Vec::new(),
        };
        let mut remaining = MAX_SESSIONS;
        let active = self
            .previous_tab()
            .filter(|_| {
                matches!(
                    self.tabs[self.active].current().read(cx).page,
                    Page::Settings(_)
                )
            })
            .unwrap_or(self.active);
        for (index, tab) in self.tabs.iter().enumerate() {
            if !matches!(tab.current().read(cx).page, Page::Terminal) {
                continue;
            }
            if snapshot.tabs.len() == MAX_TABS || tab.panes.len() > remaining {
                break;
            }
            remaining -= tab.panes.len();
            if index == active {
                snapshot.active = snapshot.tabs.len();
            }
            let panes = tab
                .panes
                .iter()
                .map(|pane| {
                    let tem = pane.read(cx);
                    tem.resume
                        .or_else(|| reference(&tem.remote.as_ref()?.target.bookmark()?))
                })
                .collect();
            snapshot.tabs.push(SavedTab {
                tree: tab.tree.clone(),
                focused: tab.focused,
                panes,
            });
        }
        settings.session = snapshot.valid().then_some(snapshot);
        if preferences::set(settings).is_err() {
            eprintln!("Could not save the terminal layout.");
        }
    }

    pub(super) fn restore(snapshot: Snapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tabs: Vec<_> = snapshot
            .tabs
            .into_iter()
            .map(|tab| {
                let panes = tab
                    .panes
                    .into_iter()
                    .map(|id| {
                        let pane = Self::pane(Page::Terminal, window, cx);
                        pane.update(cx, |tem, _| tem.resume = id);
                        pane
                    })
                    .collect();
                Tab {
                    panes,
                    focused: tab.focused,
                    tree: tab.tree,
                }
            })
            .collect();
        let current = tabs[snapshot.active].current();
        let focus = current.read(cx).focus.clone();
        window.focus(&focus, cx);
        Self::resume(current, window, cx);
        Self {
            tabs,
            active: snapshot.active,
            drag: None,
            confirming_exit: false,
            previous: None,
        }
    }

    pub(super) fn resume(target: &Entity<Tem>, window: &mut Window, cx: &mut Context<Self>) {
        if target.read(cx).resume.is_some() {
            target.update(cx, |tem, cx| {
                if let Some(bookmark) = tem.resume.take().and_then(lookup) {
                    tem.connect_bookmark(
                        bookmark,
                        LoginMode::Automatic,
                        ShellPlacement::Pane,
                        window,
                        cx,
                    );
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_rejects_invalid_layout_and_contains_only_matching_references() {
        let mut item = Bookmark {
            name: "host".into(),
            username: "local".into(),
            address: "example.org".into(),
            ..Default::default()
        };
        let original = reference(&item).unwrap();
        item.address = "other.example.org".into();
        assert_ne!(reference(&item), Some(original));
        let mut snapshot = Snapshot {
            active: 0,
            tabs: vec![SavedTab {
                tree: Tree::Leaf,
                focused: 0,
                panes: vec![Some(original)],
            }],
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        assert!(!json.contains("example.org"));
        assert!(serde_json::from_str::<Snapshot>(&json).unwrap().valid());
        snapshot.tabs[0].focused = 1;
        assert!(!snapshot.valid());
        snapshot.tabs[0].panes.push(None);
        assert!(!snapshot.valid());
        snapshot.tabs[0].tree.split(0, Axis::Down);
        assert!(snapshot.valid());
        snapshot.active = 1;
        assert!(!snapshot.valid());
    }
}
