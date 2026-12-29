//! Only the SSH authority is supported. Do not accept passwords, commands,
//! URL query parameters or paths in a field that is visible on screen.
use crate::{bookmarks::Bookmark, ssh::Endpoint};
use std::fmt::Write;

pub(super) const LIMIT: usize = 4096;

fn authority(text: &str) -> &str {
    if text
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("ssh://"))
    {
        &text[6..]
    } else {
        text
    }
}

pub(super) fn has_password(text: &str) -> bool {
    authority(text.trim())
        .split_once('@')
        .is_some_and(|(user, _)| user.contains(':') || user.contains("%3A") || user.contains("%3a"))
}

pub(super) fn display(user: &str, address: &str, hidden: bool) -> String {
    let mut uri = String::from("ssh://");
    for ch in user.chars() {
        if ch.is_alphanumeric() || "-._~".contains(ch) {
            uri.push(ch);
        } else {
            for byte in ch.encode_utf8(&mut [0; 4]).bytes() {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
    }
    if !user.is_empty() {
        uri.push('@');
    }
    uri.push_str(if hidden { "••••" } else { address });
    uri
}

fn decode_user(user: &str) -> Option<String> {
    let mut bytes = user.bytes();
    let mut out = Vec::with_capacity(user.len());
    while let Some(byte) = bytes.next() {
        out.push(if byte == b'%' {
            let a = char::from(bytes.next()?).to_digit(16)?;
            let b = char::from(bytes.next()?).to_digit(16)?;
            (a * 16 + b) as u8
        } else {
            byte
        });
    }
    let name = String::from_utf8(out).ok()?;
    (!name.is_empty()
        && name.trim() == name
        && !name.chars().any(char::is_control)
        && !name.contains(':'))
    .then_some(name)
}

pub(super) fn parse(text: &str) -> Option<Bookmark> {
    if text.len() > LIMIT || text.chars().any(char::is_control) {
        return None;
    }
    let value = authority(text.trim());
    if value.contains(['/', '?', '#']) || value.chars().any(char::is_whitespace) {
        return None;
    }
    let (username, host) = match value.split_once('@') {
        Some((user, host)) => (decode_user(user)?, host),
        None => (String::new(), value),
    };
    let address = Endpoint::parse(host).ok()?.to_string();
    Some(Bookmark {
        name: address.clone(),
        address,
        username,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authority_normalizes_before_connecting_or_bookmarking() {
        for (text, user, host) in [
            ("ssh://alice@Example.org:2201", "alice", "example.org:2201"),
            ("SSH://张三@[2001:db8::1]", "张三", "[2001:db8::1]:22"),
            ("bob@[::1]:2222", "bob", "[::1]:2222"),
            ("test.example", "", "test.example:22"),
            ("ssh://127.0.0.1:2200", "", "127.0.0.1:2200"),
        ] {
            let item = parse(text).unwrap();
            assert_eq!(item.username, user);
            assert_eq!(item.address, host);
            assert_eq!(parse(&display(user, host, false)), Some(item));
        }
        let name = r"corp\Dev Ops@研发%";
        let encoded = display(name, "example.org:22", false);
        assert_eq!(parse(&encoded).unwrap().username, name);
        assert_eq!(display("dev", "example.org:22", true), "ssh://dev@••••");
    }

    #[test]
    fn bad_uris_do_not_reach_ssh_or_bookmark_storage() {
        for value in [
            "",
            "ssh://",
            "ssh://@example",
            "ftp://user@host",
            "ssh://x:y@host",
            "ssh://user%3Apass@host",
            "a@b@example.org",
            "user%0A@host",
            "bad%XX@host",
            "host:0",
            "host:65536",
            "[::1",
            "host/path",
            "host?cmd=ls",
            "host#path",
            "ssh://host\nwhoami",
            "user@ host",
            "user@host:abc",
        ] {
            assert!(parse(value).is_none(), "{value}");
        }
        assert!(has_password("ssh://u:secret@host"));
        assert!(!has_password("ssh://u@[::1]:22"));
    }
}
