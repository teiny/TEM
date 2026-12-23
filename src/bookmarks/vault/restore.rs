use super::{Records, Scope, unique_map};
use crate::bookmarks::Bookmark;
use anyhow::{Result, ensure};
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

pub(crate) struct RestoreRecords {
    entries: Records,
    encoded_len: usize,
}

impl RestoreRecords {
    pub(crate) fn decode(raw: &RawValue) -> Result<Self> {
        let records: Records = unique_map(&mut serde_json::Deserializer::from_str(raw.get()))?;
        for (key, entry) in &records {
            ensure!(
                !key.is_empty() && !entry.username.is_empty() && !entry.secret.is_empty(),
                "Empty credential"
            );
        }
        Ok(Self {
            entries: records,
            encoded_len: raw.get().len(),
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        // Remapped slots have the same fixed length. Reserve the original
        // size so reallocation does not release intermediate plaintext.
        let mut bytes = Zeroizing::new(Vec::with_capacity(self.encoded_len));
        serde_json::to_writer(&mut *bytes, &self.entries)?;
        Ok(bytes)
    }

    pub(crate) fn remap(&mut self, old: &[Bookmark], new: &[Bookmark]) -> Result<()> {
        ensure!(old.len() == new.len(), "Missing restored bookmark");
        let mut moves = BTreeMap::new();
        let mut destinations = BTreeSet::new();
        for (before, after) in old.iter().zip(new) {
            // Only local file locations can change. Never reinterpret a
            // private key passphrase as a password or switch accounts.
            ensure!(
                before.address == after.address
                    && before.username == after.username
                    && before.key_path.is_some() == after.key_path.is_some()
                    && hop(before) == hop(after),
                "Restored login identity changed"
            );
            for ((from, username), (to, _)) in slots(before)?.into_iter().zip(slots(after)?) {
                ensure!(
                    from == to || !self.entries.contains_key(&to),
                    "Destination credential exists"
                );
                let Some(entry) = self.entries.get(&from) else {
                    continue;
                };
                ensure!(entry.username == username, "Credential account mismatch");
                if let Some(previous) = moves.get(&from) {
                    ensure!(previous == &to, "Ambiguous credential mapping");
                    continue;
                }
                ensure!(destinations.insert(to.clone()), "Conflicting credentials");
                moves.insert(from, to);
            }
        }
        // Validate all moves before changing anything. Credentials for deleted
        // bookmarks or other login choices stay in the vault as they were.
        for (from, to) in moves {
            if from != to {
                let entry = self.entries.remove(&from).unwrap();
                self.entries.insert(to, entry);
            }
        }
        Ok(())
    }
}

fn hop(bookmark: &Bookmark) -> Option<(&str, &str, bool)> {
    let hop = bookmark.jump.as_ref()?;
    Some((&hop.address, &hop.username, hop.key_path.is_some()))
}

fn slots(b: &Bookmark) -> Result<Vec<(String, &str)>> {
    let key = b.key_path.as_deref();
    let Some(hop) = &b.jump else {
        let slot = Scope::Direct.slot(&b.address, &b.username, key)?;
        return Ok(vec![(slot, &b.username)]);
    };
    // Both slots include both paths. Even changing only the jump key
    // affects the lookup of a password saved for the destination.
    let hop_key = hop.key_path.as_deref();
    let via = Scope::Via(&hop.address, &hop.username, hop_key);
    let jump = Scope::Jump(&b.address, &b.username, key);
    Ok(vec![
        (via.slot(&b.address, &b.username, key)?, &b.username),
        (
            jump.slot(&hop.address, &hop.username, hop_key)?,
            &hop.username,
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::JumpBookmark;

    fn direct(path: &str) -> Bookmark {
        Bookmark {
            username: "app".into(),
            address: "db:22".into(),
            key_path: Some(path.into()),
            ..Default::default()
        }
    }

    fn via(path: &str) -> Bookmark {
        Bookmark {
            key_path: None,
            jump: Some(JumpBookmark {
                username: "proxy".into(),
                address: "jump:22".into(),
                key_path: Some(path.into()),
            }),
            ..direct(path)
        }
    }

    fn records(json: &str) -> Result<RestoreRecords> {
        RestoreRecords::decode(serde_json::from_str(json)?)
    }

    #[test]
    fn v1_windows_paths_move_direct_and_both_jump_slots_and_keep_unrelated_records() {
        // Fixed v1 identities for the Windows path below, including a destination
        // password that depends on the jump key but has no key of its own.
        let mut saved = records(r#"{
            "tem://ssh/v1/da5d99de5a3923015b3e83562c414663f254cfa7ca17c9f7597f81a5b6e1cd91": {"username":"app","secret":"key"},
            "tem://ssh/v1/bdd33772290f290fdde1f424607088018f400c9a1db7c110a48e952bdf26f421": {"username":"app","secret":"password"},
            "tem://ssh/v1/65098f7a0dcda27841f4a64591058ced7b913d600c894d56a0adedde10b84cfd": {"username":"proxy","secret":"跳板"},
            "orphan":{"username":"user","secret":"saved"}
        }"#).unwrap();
        let source = r"C:\用户\key";
        let target = "/home/user/key";
        let old = [direct(source), via(source), via(source)];
        let new = [direct(target), via(target), via(target)];
        saved.remap(&old, &new).unwrap();
        let bytes = saved.encode().unwrap();
        let restored = RestoreRecords::decode(serde_json::from_slice(&bytes).unwrap()).unwrap();
        assert_eq!(restored.len(), 4);
        for ((slot, _), expected) in new[..2]
            .iter()
            .flat_map(|b| slots(b).unwrap())
            .zip(["key", "password", "跳板"])
        {
            assert_eq!(restored.entries[&slot].secret.as_str(), expected);
        }
        assert_eq!(restored.entries["orphan"].secret.as_str(), "saved");
    }

    #[test]
    fn remapping_cannot_overwrite_credentials_or_change_identity() {
        let a = direct("/a");
        let b = direct("/b");
        let c = direct("/c");
        let mut saved = records(&format!(
            r#"{{"{}":{{"username":"app","secret":"a"}},"{}":{{"username":"app","secret":"b"}}}}"#,
            slots(&a).unwrap()[0].0,
            slots(&b).unwrap()[0].0,
        ))
        .unwrap();
        let before = saved.encode().unwrap();
        let old = [a.clone(), b.clone()];
        for invalid in [
            [c.clone(), a.clone()],
            [c.clone(), c.clone()],
            [
                c.clone(),
                Bookmark {
                    username: "other".into(),
                    ..b.clone()
                },
            ],
            [
                c.clone(),
                Bookmark {
                    key_path: None,
                    ..b.clone()
                },
            ],
        ] {
            assert!(saved.remap(&old, &invalid).is_err());
            assert!(saved.encode().unwrap() == before);
        }
    }

    #[test]
    fn malformed_or_duplicate_credentials_are_rejected() {
        for json in [
            r#"{"s":{"username":"u","secret":""}}"#,
            r#"{"s":{"username":"u","secret":"x","log":"ignored"}}"#,
            r#"{"s":{"username":"u","secret":"x"},"\u0073":{"username":"u","secret":"y"}}"#,
        ] {
            assert!(records(json).is_err());
        }
    }
}
