//! Electerm's parse-bookmark-import.js accepts arrays, a single record and
//! an export containing bookmarks plus flat, ID-linked bookmarkGroups.
use std::{collections::VecDeque, net::Ipv6Addr};

use anyhow::{Context, bail};
use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::bookmarks::store::JumpBookmark;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    id: String,
    title: String,
    #[serde(default)]
    bookmark_ids: Vec<String>,
    #[serde(default)]
    bookmark_group_ids: Vec<String>,
}

fn safe(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

// A tree has one parent per child. Never flatten a broken group graph into
// root-level bookmarks. Work iteratively even for malicious cyclic input.
fn paths(groups: &[Group]) -> Result<Vec<String>> {
    ensure!(groups.len() <= MAX_GROUPS, "Too many Electerm groups");
    let mut ids = HashMap::new();
    for (i, group) in groups.iter().enumerate() {
        ensure!(
            !group.id.is_empty() && ids.insert(&group.id, i).is_none(),
            "Invalid group ID"
        );
    }
    let mut nested = vec![false; groups.len()];
    let mut children = vec![Vec::new(); groups.len()];
    for (i, group) in groups.iter().enumerate() {
        for id in &group.bookmark_group_ids {
            let &child = ids.get(id).context("Missing child group")?;
            ensure!(!nested[child], "Repeated child group");
            nested[child] = true;
            children[i].push(child);
        }
    }
    let roots = (0..groups.len())
        .filter(|i| !nested[*i])
        .collect::<Vec<_>>();
    let mut queue = VecDeque::from([(String::new(), roots)]);
    let mut paths = vec![String::new(); groups.len()];
    while let Some((prefix, siblings)) = queue.pop_front() {
        let mut names = Names::default();
        for i in siblings {
            let title = &groups[i].title;
            ensure!(
                safe(title) && !title.contains('/') && !matches!(title.trim(), "" | "." | ".."),
                "Invalid group name"
            );
            let path = format!("{prefix}{}", names.unique(title.trim()));
            ensure!(
                path.len() <= 1024 && path.split('/').count() <= 32,
                "Group path too long"
            );
            if !children[i].is_empty() {
                queue.push_back((format!("{path}/"), std::mem::take(&mut children[i])));
            }
            paths[i] = path;
        }
    }
    ensure!(
        paths.iter().all(|p| !p.is_empty()),
        "Cyclic group structure"
    );
    Ok(paths)
}

fn hops(row: &Value) -> Option<&[Value]> {
    match &row["connectionHoppings"] {
        Value::Null => Some(&[]),
        Value::Array(entries) => Some(entries),
        _ => None,
    }
}

fn connection(row: &Value) -> Option<JumpBookmark> {
    // Older Electerm SSH entries have a host but no explicit protocol.
    let protocol = match &row["type"] {
        Value::Null => "",
        value => value.as_str()?.trim(),
    };
    if !protocol.is_empty() && !protocol.eq_ignore_ascii_case("ssh") {
        return None;
    }
    if !matches!(row["enableSsh"], Value::Null | Value::Bool(true))
        || (!row["proxy"].is_null() && !row["proxy"].as_str()?.is_empty())
    {
        return None;
    }
    let host = row["host"].as_str()?;
    let username = row["username"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| row["user"].as_str())?;
    if host.len() > 255 || username.len() > 256 || !safe(host) || !safe(username) {
        return None;
    }
    let port = match &row["port"] {
        Value::Null => 22,
        Value::String(s) if s.is_empty() => 22,
        Value::String(s) if s.bytes().all(|b| b.is_ascii_digit()) => s.parse::<u16>().ok()?,
        Value::Number(n) => u16::try_from(n.as_u64()?).ok()?,
        _ => return None,
    };
    let address = if host.contains(':') {
        let ip = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host);
        format!("[{}]:{port}", ip.parse::<Ipv6Addr>().ok()?)
    } else {
        format!("{host}:{port}")
    };
    Some(JumpBookmark {
        address,
        username: username.into(),
        key_path: None,
    })
}

// Explicit allowlist. Electerm paths to key files, secrets, scripts, local
// directories, profiles and tunnel rules never become part of a TEM backup.
fn bookmark(row: &Value) -> Option<Bookmark> {
    let target = connection(row)?;
    let jump = match hops(row)? {
        [] => None,
        [hop] if hops(hop)?.is_empty() => Some(connection(hop)?),
        _ => return None,
    };
    let title = match &row["title"] {
        Value::Null => "",
        value => value.as_str()?,
    };
    let directory = match &row["startDirectoryRemote"] {
        Value::Null => "",
        value => value.as_str()?,
    };
    if !safe(title) || !safe(directory) || title.len() > 512 || directory.len() > 4096 {
        return None;
    }
    let mut item = Bookmark {
        name: if title.trim().is_empty() {
            row["host"].as_str()?.into()
        } else {
            title.into()
        },
        address: target.address,
        username: target.username,
        jump,
        directory: directory.into(),
        ..Default::default()
    };
    item.normalize().ok()?;
    Some(item)
}

pub(super) fn parse(input: &[u8]) -> Result<Preview> {
    let source: Value = serde_json::from_slice(input)
        .ok()
        .context("Invalid bookmark JSON")?;
    let (rows, groups): (_, Vec<Group>) = match source {
        Value::Array(rows) => (rows, Vec::new()),
        Value::Object(mut data)
            if data.contains_key("bookmarks") && !data.contains_key("items") =>
        {
            let Some(Value::Array(rows)) = data.remove("bookmarks") else {
                bail!("Expected a bookmark array")
            };
            let groups = match data.remove("bookmarkGroups") {
                None => Vec::new(),
                Some(value) => serde_json::from_value(value)
                    .ok()
                    .context("Invalid bookmark groups")?,
            };
            (rows, groups)
        }
        row if row.get("host").is_some() && row.get("items").is_none() => (vec![row], Vec::new()),
        _ => bail!("Unsupported bookmark file"),
    };
    ensure!(rows.len() <= MAX_ITEMS, "Too many Electerm entries");
    let paths = paths(&groups)?;
    let mut owners = HashMap::<&str, Vec<usize>>::new();
    for (i, group) in groups.iter().enumerate() {
        for id in &group.bookmark_ids {
            owners.entry(id).or_default().push(i);
        }
    }
    let mut result = Preview {
        electerm: true,
        ..Default::default()
    };
    let mut ids = HashSet::new();
    for row in &rows {
        let owners = if let Some(id) = row.get("id").and_then(Value::as_str) {
            ensure!(!id.is_empty() && ids.insert(id), "Invalid bookmark ID");
            owners.get(id)
        } else {
            None
        };
        let Some(item) = bookmark(row) else {
            result.skipped += 1;
            continue;
        };
        if let Some(indices) = owners {
            // A bookmark can belong to multiple categories. Bound expansion
            // before making copies of any of its metadata.
            ensure!(
                result.items.len() + indices.len() <= MAX_ITEMS,
                "Too many bookmark memberships"
            );
            for &i in indices {
                result.items.push(Bookmark {
                    group: paths[i].clone(),
                    ..item.clone()
                });
            }
        } else {
            result.items.push(item);
        }
    }
    result.groups = paths;
    Ok(result)
}
