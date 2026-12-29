use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) enum Row {
    Group(usize),
    Host(usize),
}

impl Row {
    pub(super) fn display_title(self, book: &Book) -> String {
        match self {
            Row::Host(i) => crate::preferences::network::current()
                .name(self.title(book), &book.items()[i].address),
            Row::Group(_) => self.title(book).to_owned(),
        }
    }

    pub(super) fn activates(self, clicks: usize, double_click: bool) -> bool {
        clicks
            == if double_click && matches!(self, Self::Host(_)) {
                2
            } else {
                1
            }
    }

    pub fn group(self, book: &Book) -> &str {
        match self {
            Row::Host(i) => &book.items()[i].group,
            Row::Group(i) => &book.groups()[i],
        }
    }

    pub fn title(self, book: &Book) -> &str {
        match self {
            Row::Host(i) => &book.items()[i].name,
            Row::Group(i) => book.groups()[i].rsplit('/').next().unwrap(),
        }
    }
}

pub(super) fn under(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.into()
    } else {
        format!("{parent}/{name}")
    }
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(group, _)| group)
}

pub(super) fn rows(book: &Book, query: &str, closed: &HashSet<String>) -> Vec<Row> {
    let mut rows = vec![];
    let mut hosts: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut children: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for i in book.search(query) {
        hosts.entry(&book.items()[i].group).or_default().push(i);
    }
    for (i, group) in book.groups().iter().enumerate() {
        children.entry(parent(group)).or_default().push(i);
    }
    let search = query.trim().to_lowercase();
    let mut todo = vec![("", false)];
    // Stack a return visit for the hosts after the nested groups.
    while let Some((path, visited)) = todo.pop() {
        if visited {
            if let Some(indices) = hosts.get(path) {
                rows.extend(indices.iter().copied().map(Row::Host));
            }
            continue;
        }
        if !path.is_empty() {
            let i = book
                .groups()
                .binary_search_by(|g| g.as_str().cmp(path))
                .unwrap();
            rows.push(Row::Group(i));
            if search.is_empty() && closed.contains(path) {
                continue;
            }
        }
        todo.push((path, true));
        if let Some(sub) = children.get(path) {
            for &i in sub.iter().rev() {
                todo.push((&book.groups()[i], false));
            }
        }
    }
    if !search.is_empty() {
        let mut visible = HashSet::new();
        for row in &rows {
            let path = row.group(book);
            if matches!(row, Row::Host(_))
                || search
                    .split_whitespace()
                    .all(|s| path.to_lowercase().contains(s))
            {
                let mut p = path;
                while !p.is_empty() && visible.insert(p) {
                    p = parent(p);
                }
            }
        }
        rows.retain(|r| matches!(r, Row::Host(_)) || visible.contains(r.group(book)));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn double_click_changes_host_activation_only() {
        assert!(Row::Host(0).activates(1, false));
        assert!(!Row::Host(0).activates(2, false));
        assert!(!Row::Host(0).activates(1, true));
        assert!(Row::Host(0).activates(2, true));
        assert!(!Row::Host(0).activates(3, true));
        assert!(Row::Group(0).activates(1, true));
        assert!(!Row::Group(0).activates(2, true));
    }

    #[test]
    fn tree_preserves_empty_groups_and_expands_only_matching_ancestors_for_search() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::open(dir.path().join("bookmarks.json")).unwrap();
        book.add_group("开发/空组").unwrap();
        book.save(
            None,
            Bookmark {
                name: "内部".into(),
                address: "prod.example".into(),
                username: "tester".into(),
                group: "北京/业务".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let closed = HashSet::from(["北京".to_owned()]);
        assert_eq!(
            rows(&book, "", &closed),
            vec![Row::Group(0), Row::Group(2), Row::Group(3)]
        );
        assert_eq!(
            rows(&book, "北京 TEST", &closed),
            vec![Row::Group(0), Row::Group(1), Row::Host(0)]
        );
        assert_eq!(
            rows(&book, "空组", &closed),
            vec![Row::Group(2), Row::Group(3)]
        );
        assert_eq!(rows(&book, "不存在", &closed), vec![]);
    }
}
