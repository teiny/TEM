use super::*;

const VISIBLE_ROWS: f32 = 8.;
const ROW_HEIGHT: f32 = 28.;

#[derive(Clone, Copy)]
enum Target {
    Tab(gpui::EntityId),
    Bookmark(usize),
}

struct Suggestion {
    target: Target,
    label: String,
    detail: String,
}

impl AddressBar {
    fn suggestions(&self, cx: &Context<Self>) -> Vec<Suggestion> {
        if !self.searching || self.error.is_some() || self.field.marked.is_some() {
            return Vec::new();
        }
        let query = self.field.text.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let Some(owner) = self.owner.upgrade().filter(|_| !terms.is_empty()) else {
            return Vec::new();
        };
        let tabs = owner
            .read(cx)
            .address_tabs(&terms, cx)
            .into_iter()
            .map(|(id, label)| Suggestion {
                target: Target::Tab(id),
                label,
                detail: tr("标签", "Tab").to_owned(),
            });
        let network = network::current();
        let bookmarks = self.book.iter().flat_map(|book| {
            book.search_with(&query, !network.hide_address, |item| {
                network.name(&item.name, &item.address)
            })
            .into_iter()
            .map(|i| {
                let item = &book.items()[i];
                let address = if network.hide_address {
                    item.username.clone()
                } else {
                    format!("{}@{}", item.username, item.address)
                };
                Suggestion {
                    target: Target::Bookmark(i),
                    label: network.name(&item.name, &item.address),
                    detail: if item.group.is_empty() {
                        address
                    } else {
                        format!("{} · {address}", item.group)
                    },
                }
            })
        });
        tabs.chain(bookmarks).collect()
    }

    pub(super) fn move_suggestion(&mut self, down: bool, cx: &Context<Self>) {
        let len = self.suggestions(cx).len();
        self.selected = (len > 0).then(|| match self.selected {
            Some(i) if down => (i + 1).min(len - 1),
            Some(i) => i.saturating_sub(1),
            None if down => 0,
            None => len - 1,
        });
        if let Some(index) = self.selected {
            self.scroll.scroll_to_item(index);
        }
    }

    pub(super) fn accept_suggestion(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(result) = self
            .selected
            .and_then(|i| self.suggestions(cx).into_iter().nth(i))
        else {
            return false;
        };
        self.choose(result.target, w, cx);
        true
    }

    fn choose(&mut self, target: Target, w: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        match target {
            Target::Tab(id) => {
                self.dismiss(w, cx);
                owner.update(cx, |tem, cx| tem.select_address_tab(id, w, cx));
            }
            Target::Bookmark(index) => {
                let Some(bookmark) = self
                    .book
                    .as_ref()
                    .and_then(|b| b.items().get(index))
                    .cloned()
                else {
                    return;
                };
                self.dismiss(w, cx);
                owner.update(cx, |tem, cx| {
                    tem.open_ssh_address(AddressConnection::Saved(bookmark), false, w, cx)
                });
            }
        }
    }

    pub(super) fn dropdown(&self, w: &Window, cx: &Context<Self>) -> Option<gpui::Stateful<Div>> {
        let results = self.suggestions(cx);
        if results.is_empty() {
            return None;
        }
        let rows = ((w.viewport_size().height - px(75.)) / px(ROW_HEIGHT))
            .floor()
            .clamp(1., VISIBLE_ROWS);
        Some(
            div()
                .id("ssh-address-suggestions")
                .mt_1()
                .max_h(px(ROW_HEIGHT * rows + 2.))
                .relative()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .rounded(px(5.))
                .bg(rgb(0x252525))
                .border_1()
                .border_color(rgb(0x414141))
                .shadow_lg()
                .children(results.into_iter().enumerate().map(|(i, result)| {
                    let glyph = match &result.target {
                        Target::Tab(_) => Icon::Terminal,
                        Target::Bookmark(_) => Icon::Bookmark,
                    };
                    div()
                        .id(("ssh-address-result", i))
                        .h(px(ROW_HEIGHT))
                        .flex_none()
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .when(self.selected == Some(i), |d| d.bg(rgb(0x264f78)))
                        .hover(|d| d.bg(rgb(0x37373d)))
                        .on_click(cx.listener(move |bar, _, w, cx| {
                            if bar.focus.is_focused(w) {
                                bar.choose(result.target, w, cx);
                            }
                        }))
                        .child(icon(glyph, 15., 0x75beff))
                        .child(div().flex_1().min_w_0().truncate().child(result.label))
                        .child(
                            div()
                                .max_w_1_2()
                                .truncate()
                                .text_color(rgb(MUTED))
                                .child(result.detail),
                        )
                })),
        )
    }
}
