//! Host filenames are working-copy aliases, never evidence identities.
use inodex::filesystem::{DirEntry, FileKind};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

fn family(name: &str) -> (&str, &str) {
    for suffix in ["-wal", "-shm", "-journal"] {
        if let Some(base) = name.strip_suffix(suffix) {
            return (base, suffix);
        }
    }
    (name, "")
}

fn component(name: &str, raw: Option<&[u8]>, collision: bool) -> String {
    let (base, suffix) = family(name);
    let raw_base = raw
        .and_then(|bytes| bytes.strip_suffix(suffix.as_bytes()))
        .unwrap_or(base.as_bytes());
    let trailing = base.trim_end_matches(['.', ' ']).len();
    let reserved = base
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_uppercase();
    let device = matches!(
        reserved.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        reserved.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    // '~' is URI-unreserved: SQLite URI readers must not decode our aliases
    // back into Windows-invalid characters (as they would with '%XX').
    let mut output = if device {
        "~00".to_owned()
    } else {
        String::new()
    };
    if std::str::from_utf8(raw_base).is_err() {
        let trailing = raw_base
            .iter()
            .rposition(|b| !matches!(b, b'.' | b' '))
            .map_or(0, |i| i + 1);
        for (offset, byte) in raw_base.iter().enumerate() {
            if !byte.is_ascii()
                || *byte < b' '
                || b"<>:\"/\\|?*%~#".contains(byte)
                || offset >= trailing
                || (collision && byte.is_ascii_uppercase())
            {
                output.push_str(&format!("~{byte:02X}"));
            } else {
                output.push(*byte as char);
            }
        }
    } else {
        for (offset, ch) in base.char_indices() {
            if ch < ' '
                || "<>:\"/\\|?*%~#".contains(ch)
                || offset >= trailing
                || (collision && ch.is_uppercase())
            {
                let mut buffer = [0; 4];
                for byte in ch.encode_utf8(&mut buffer).as_bytes() {
                    output.push_str(&format!("~{byte:02X}"));
                }
            } else {
                output.push(ch);
            }
        }
    }
    if output.encode_utf16().count() > 220 {
        let extension = base.rsplit_once('.').map(|(_, ext)| ext).filter(|ext| {
            !ext.is_empty() && ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        });
        output = format!("~00long-{:x}", Sha256::digest(raw_base));
        if let Some(extension) = extension {
            output.push('.');
            output.push_str(extension);
        }
    }
    output.push_str(suffix);
    output
}

pub(super) fn working_names(entries: &[DirEntry]) -> Result<Vec<String>, String> {
    let mut spellings: HashMap<String, Option<&str>> = HashMap::new();
    for entry in entries
        .iter()
        .filter(|e| matches!(e.kind, FileKind::File | FileKind::Directory))
    {
        if entry.name.is_empty()
            || matches!(entry.name.as_str(), "." | "..")
            || entry.name.contains(['/', '\0'])
        {
            return Err(format!(
                "Invalid evidence directory entry: {:?}",
                entry.name
            ));
        }
        let base = family(&entry.name).0;
        spellings
            .entry(base.to_uppercase())
            .and_modify(|spelling| {
                if *spelling != Some(base) {
                    *spelling = None;
                }
            })
            .or_insert(Some(base));
    }
    let mut used = HashSet::new();
    entries
        .iter()
        .map(|entry| {
            if !matches!(entry.kind, FileKind::File | FileKind::Directory) {
                return Ok(entry.name.clone());
            }
            let collision = spellings[&family(&entry.name).0.to_uppercase()].is_none();
            let name = component(&entry.name, entry.raw_name.as_deref(), collision);
            if !used.insert(name.to_uppercase()) {
                return Err(format!(
                    "Duplicate evidence filename identity: {:?}",
                    entry.name
                ));
            }
            Ok(name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(name: &str) -> DirEntry {
        DirEntry {
            id: 1,
            name: name.into(),
            kind: FileKind::File,
            size: 0,
            allocated: true,
            aliases: vec![],
            raw_name: None,
        }
    }
    #[test]
    fn names_are_safe_distinct_and_keep_sqlite_families_together() {
        let names = [
            ".policy.db.",
            ".policy.db.-wal",
            "AA:BB.json",
            "AA%3ABB.json",
            "AUX.db",
            "AUX.db-wal",
            "Case.db",
            "case.db",
            "Case.db-wal",
            "case.db-wal",
            "trailing ",
            "normal.db",
        ];
        let mapped = working_names(&names.iter().map(|n| entry(n)).collect::<Vec<_>>()).unwrap();
        for name in &mapped {
            super::super::validate_name(name).unwrap();
        }
        assert_eq!(
            mapped
                .iter()
                .map(|n| n.to_uppercase())
                .collect::<HashSet<_>>()
                .len(),
            names.len()
        );
        assert_eq!(mapped[0], ".policy.db~2E");
        assert!(mapped.iter().all(|name| !name.contains(['%', '#', '?'])));
        for (base, wal) in [(0, 1), (4, 5), (6, 8), (7, 9)] {
            assert_eq!(mapped[wal], format!("{}-wal", mapped[base]));
        }
        assert_eq!(mapped[11], "normal.db");
    }
    #[test]
    fn invalid_utf8_and_long_encoded_names_do_not_alias() {
        let mut a = entry("bad�.db");
        a.raw_name = Some(b"bad\xff.db".to_vec());
        let mut b = a.clone();
        b.raw_name = Some(b"bad\xfe.db".to_vec());
        let mapped = working_names(&[a, b, entry(&format!("{}.db", ":".repeat(250)))]).unwrap();
        assert_ne!(mapped[0], mapped[1]);
        for name in mapped {
            super::super::validate_name(&name).unwrap();
            assert!(name.encode_utf16().count() <= 255);
        }
    }
}
