use super::*;

pub(crate) enum AddressConnection {
    Typed(Bookmark),
    Saved(Bookmark),
    Via(Bookmark),
}

// An address alone cannot identify a credential if profiles use different
// groups, keys or routes for the same account.
fn unique_profile(items: &[Bookmark], input: &Bookmark) -> Option<Bookmark> {
    if input.username.is_empty() {
        return None;
    }
    let mut matches = items
        .iter()
        .filter(|item| item.address == input.address && item.username == input.username);
    let profile = matches.next()?;
    matches.next().is_none().then(|| profile.clone())
}

impl Tem {
    pub(crate) fn address_tabs(
        &self,
        terms: &[&str],
        cx: &gpui::App,
    ) -> Vec<(gpui::EntityId, String)> {
        let Some(workspace) = self
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.upgrade())
        else {
            return Vec::new();
        };
        workspace
            .read(cx)
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| {
                let pane = tab.current();
                let label = tab.label(index, pane.read(cx));
                let searchable = label.to_lowercase();
                terms
                    .iter()
                    .all(|term| searchable.contains(term))
                    .then(|| (pane.entity_id(), label))
            })
            .collect()
    }

    pub(crate) fn select_address_tab(
        &self,
        id: gpui::EntityId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace.clone() else {
            return;
        };
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                if let Some(index) = ws
                    .tabs
                    .iter()
                    .position(|tab| tab.panes.iter().any(|pane| pane.entity_id() == id))
                {
                    ws.act(Action::Select(index), window, cx);
                }
            });
        });
    }

    pub(crate) fn open_ssh_address(
        &mut self,
        connection: AddressConnection,
        in_pane: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog_open() || !self.composition.text.is_empty() {
            return;
        }
        let (connection, placement) = if self.workspace.is_some() {
            let Some(connection) = self.resolve_address(connection) else {
                return;
            };
            let placement =
                if in_pane && matches!(self.page, Page::Terminal) && self.remote.is_none() {
                    ShellPlacement::Pane
                } else {
                    ShellPlacement::Tab {
                        show_bookmarks: false,
                    }
                };
            (connection, placement)
        } else {
            (connection, ShellPlacement::Pane)
        };
        self.connect_address(connection, placement, window, cx);
    }

    fn resolve_address(&self, connection: AddressConnection) -> Option<AddressConnection> {
        match connection {
            AddressConnection::Typed(input) => {
                match self
                    .local_book()
                    .ok()
                    .and_then(|book| unique_profile(book.items(), &input))
                {
                    Some(saved) => Some(AddressConnection::Saved(saved)),
                    None => Some(AddressConnection::Typed(input)),
                }
            }
            AddressConnection::Saved(saved) => self
                .local_book()
                .is_ok_and(|book| book.items().contains(&saved))
                .then_some(AddressConnection::Saved(saved)),
            AddressConnection::Via(_) => Some(connection),
        }
    }

    fn connect_address(
        &mut self,
        connection: AddressConnection,
        placement: ShellPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match connection {
            AddressConnection::Typed(input) => self.connect_uri(input, placement, window, cx),
            AddressConnection::Saved(saved) => {
                self.connect_bookmark(saved, LoginMode::Automatic, placement, window, cx)
            }
            AddressConnection::Via(input) => self.connect_via_uri(input, placement, window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_only_reuse_unambiguous_saved_identities() {
        let mut input = Bookmark {
            address: "server:22".into(),
            username: "alice".into(),
            ..Default::default()
        };
        let mut saved = input.clone();
        saved.name = "work".into();
        let mut other = saved.clone();
        other.username = "bob".into();
        let mut items = vec![saved.clone(), other];
        assert_eq!(unique_profile(&items, &input), Some(saved.clone()));
        input.address = "server:2222".into();
        assert!(unique_profile(&items, &input).is_none());
        input.address = saved.address.clone();
        input.username.clear();
        assert!(unique_profile(&items, &input).is_none());
        input.username = saved.username.clone();
        items.push(Bookmark {
            name: "other".into(),
            ..saved
        });
        assert!(unique_profile(&items, &input).is_none());
    }
}
