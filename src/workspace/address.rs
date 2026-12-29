use super::*;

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
    pub(crate) fn open_ssh_uri(
        &mut self,
        bookmark: Bookmark,
        create_bookmark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog_open() || !self.composition.text.is_empty() {
            return;
        }
        if create_bookmark {
            return self.draft_bookmark(bookmark, window, cx);
        }
        let Some(workspace) = self.workspace.clone() else {
            return self.connect_uri(bookmark, window, cx);
        };
        let source = cx.entity_id();
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                let pane = ws.tabs[ws.active].current();
                if pane.entity_id() != source {
                    return;
                }
                let saved = pane
                    .read(cx)
                    .local_book()
                    .ok()
                    .and_then(|book| unique_profile(book.items(), &bookmark));
                if let Some(next) = ws.new_ssh_tab(window, cx) {
                    next.update(cx, |tem, cx| match saved {
                        Some(saved) => {
                            tem.connect_bookmark(saved, LoginMode::Automatic, window, cx)
                        }
                        None => tem.connect_uri(bookmark, window, cx),
                    });
                }
            });
        });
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
