use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Indicator {
    pub kind: String,
    pub value: String,
    pub byte_offset: usize,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub analyzer_version: String,
    pub format: String,
    pub sampled_bytes: usize,
    pub source_size: u64,
    pub truncated: bool,
    pub entropy: f64,
    pub printable_ratio: f64,
    pub indicators: Vec<Indicator>,
    pub strings: Vec<Indicator>,
    pub fields: Vec<String>,
    pub limitations: Vec<String>,
}
pub fn analyze(bytes: &[u8], size: u64) -> Profile {
    let mut counts = [0u64; 256];
    let mut printable = 0;
    for &byte in bytes {
        counts[byte as usize] += 1;
        if byte.is_ascii_graphic() || byte.is_ascii_whitespace() {
            printable += 1;
        }
    }
    let n = bytes.len().max(1) as f64;
    let entropy = counts
        .iter()
        .filter(|&&v| v > 0)
        .map(|&v| {
            let p = v as f64 / n;
            -p * p.log2()
        })
        .sum();
    let text = std::str::from_utf8(bytes).ok();
    let trim = text.unwrap_or("").trim_start();
    let format = if bytes.starts_with(b"SQLite format 3\0") {
        "SQLite"
    } else if bytes.starts_with(b"bplist00") {
        "Binary plist"
    } else if bytes.starts_with(b"\x37\x7f\x06\x82") || bytes.starts_with(b"\x37\x7f\x06\x83") {
        "SQLite WAL"
    } else if trim.starts_with('{') || trim.starts_with('[') {
        "JSON candidate"
    } else if trim.starts_with('<') {
        "XML candidate"
    } else if bytes.starts_with(b"PK\x03\x04") {
        "ZIP"
    } else if printable as f64 / n > 0.85 {
        "Text"
    } else {
        "Binary"
    };
    let mut profile=Profile{analyzer_version:"deterministic-v1".into(),format:format.into(),sampled_bytes:bytes.len(),source_size:size,truncated:size>bytes.len() as u64,entropy,printable_ratio:printable as f64/n,indicators:vec![],strings:vec![],fields:vec![],limitations:vec!["A bounded prefix sample does not establish whole-file contents. Entropy does not establish encryption. Indicator patterns are observations, not confirmed artifact semantics.".into()]};
    static PATTERNS: OnceLock<Vec<(&str, regex::bytes::Regex)>> = OnceLock::new();
    let patterns=PATTERNS.get_or_init(||[
  ("MAC address",r"(?i)\b(?:[0-9a-f]{2}:){5}[0-9a-f]{2}\b"),
  ("UUID",r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b"),
  ("Email candidate",r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"),
  ("URL",r#"https?://[^\s\x00<>"']{1,256}"#),
  ("IPv4 candidate",r"\b(?:[0-9]{1,3}\.){3}[0-9]{1,3}\b"),
  ("ISO timestamp candidate",r"\b[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?(?:Z|[+-][0-9]{2}:[0-9]{2})?")
 ].into_iter().map(|(kind,pattern)|(kind,regex::bytes::Regex::new(pattern).expect("static pattern"))).collect());
    for (kind, pattern) in patterns {
        for value in pattern.find_iter(bytes).take(32) {
            if *kind == "IPv4 candidate"
                && std::str::from_utf8(value.as_bytes())
                    .ok()
                    .and_then(|v| v.parse::<std::net::Ipv4Addr>().ok())
                    .is_none()
            {
                continue;
            }
            profile.indicators.push(Indicator {
                kind: (*kind).into(),
                value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
                byte_offset: value.start(),
            });
        }
    }
    let mut start = 0;
    for end in 0..=bytes.len() {
        if end == bytes.len() || !bytes[end].is_ascii_graphic() {
            if end - start >= 6 && profile.strings.len() < 32 {
                profile.strings.push(Indicator {
                    kind: "ASCII string".into(),
                    value: String::from_utf8_lossy(&bytes[start..end.min(start + 256)])
                        .into_owned(),
                    byte_offset: start,
                });
            }
            start = end + 1;
        }
    }
    if format == "JSON candidate" && !profile.truncated {
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) {
            profile.format = "JSON".into();
            fn visit(value: &serde_json::Value, path: &str, out: &mut Vec<String>, depth: usize) {
                if depth > 6 || out.len() >= 128 {
                    return;
                }
                if let Some(object) = value.as_object() {
                    for (key, value) in object.iter().take(128) {
                        if out.len() >= 128 {
                            break;
                        }
                        let field = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
                        if field.len() > 1024 {
                            continue;
                        }
                        out.push(field.clone());
                        visit(value, &field, out, depth + 1);
                    }
                } else if let Some(array) = value.as_array() {
                    for value in array.iter().take(2) {
                        visit(value, &format!("{path}/*"), out, depth + 1);
                    }
                }
            }
            visit(&value, "", &mut profile.fields, 0);
        }
    }
    if format == "XML candidate" {
        let mut reader = quick_xml::Reader::from_reader(bytes);
        let mut fields = std::collections::BTreeSet::new();
        let mut valid = true;
        for _ in 0..4096 {
            match reader.read_event() {
                Ok(quick_xml::events::Event::Start(e)) | Ok(quick_xml::events::Event::Empty(e)) => {
                    fields.insert(
                        String::from_utf8_lossy(e.name().as_ref())
                            .chars()
                            .take(256)
                            .collect::<String>(),
                    );
                    if fields.len() >= 128 {
                        break;
                    }
                }
                Ok(quick_xml::events::Event::Eof) => break,
                Err(_) => {
                    valid = false;
                    break;
                }
                _ => {}
            }
        }
        profile.fields = fields.into_iter().collect();
        if valid && !profile.truncated {
            profile.format = "XML".into();
        }
    }
    profile
}
pub fn rank(table: &str, columns: &[super::sqlite::Column], covered: bool) -> (i64, Vec<String>) {
    let mut score = 10;
    let mut reasons = vec!["Structured SQLite table or view observed".into()];
    if !covered {
        score += 10;
        reasons.push(
            "No explicit table provenance in matching artifact results; coverage is unknown".into(),
        );
    }
    let fields = columns
        .iter()
        .map(|c| c.name.to_lowercase())
        .collect::<Vec<_>>();
    for (label, tokens, weight) in [
        (
            "Timestamp-like field names",
            vec!["timestamp", "time", "date"],
            10,
        ),
        (
            "Device/account-like field names",
            vec!["device", "mac", "account", "uuid"],
            15,
        ),
        (
            "Communication-like field names",
            vec!["sender", "recipient", "message", "body"],
            15,
        ),
    ] {
        if fields.iter().any(|c| tokens.iter().any(|t| c.contains(t))) {
            score += weight;
            reasons.push(format!("{label}; semantics require validation"));
        }
    }
    if fields.iter().any(|c| c.contains("lat")) && fields.iter().any(|c| c.contains("lon")) {
        score += 15;
        reasons.push(
            "Paired latitude/longitude-like field names; numeric validation is still required"
                .into(),
        );
    }
    if table.starts_with("sqlite_") {
        score = 0;
    }
    (score, reasons)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indicators_keep_original_offsets_and_do_not_infer_encryption() {
        let p = analyze(
            b"\xff device 00:11:22:33:44:55 at 2026-01-01T12:00:00Z 999.999.999.999",
            100,
        );
        assert_eq!(p.indicators[0].byte_offset, 9);
        assert!(!p.indicators.iter().any(|i| i.kind == "IPv4 candidate"));
        assert!(p.truncated);
        assert!(p.limitations[0].contains("does not establish encryption"));
    }
    #[test]
    fn bounded_structures_and_rank_are_observations() {
        let p = analyze(br#"{"messages":[{"body":"hi"}]}"#, 28);
        assert!(p.fields.iter().any(|f| f.ends_with("/body")));
        let (score, reasons) = rank(
            "connections",
            &[super::super::sqlite::Column {
                name: "device_time".into(),
                declared_type: "INTEGER".into(),
                primary_key: false,
            }],
            false,
        );
        assert!(score > 10);
        assert!(reasons.iter().any(|r| r.contains("validation")));
    }
}
