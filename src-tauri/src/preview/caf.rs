use super::{FileFormatDetail, FileFormatPreview};

#[derive(Clone, Copy)]
pub(super) struct Description {
    pub rate: f64,
    pub codec: [u8; 4],
    pub flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub channels: u32,
    pub bits: u32,
}

pub(super) fn description(bytes: &[u8]) -> Option<Description> {
    if bytes.len() < 52
        || &bytes[..4] != b"caff"
        || &bytes[4..6] != b"\0\x01"
        || &bytes[8..12] != b"desc"
        || i64::from_be_bytes(bytes[12..20].try_into().ok()?) != 32
    {
        return None;
    }
    let word = |offset: usize| u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap());
    Some(Description {
        rate: f64::from_be_bytes(bytes[20..28].try_into().ok()?),
        codec: bytes[28..32].try_into().ok()?,
        flags: word(32),
        bytes_per_packet: word(36),
        frames_per_packet: word(40),
        channels: word(44),
        bits: word(48),
    })
}

pub fn preview(path: &str, bytes: &[u8]) -> Option<FileFormatPreview> {
    if bytes.len() < 8 || &bytes[..4] != b"caff" {
        return None;
    }
    let detail = |label: &str, value: String| FileFormatDetail {
        label: label.into(),
        value,
    };
    let mut details = vec![
        detail("Container", "Apple Core Audio Format".into()),
        detail(
            "Version",
            u16::from_be_bytes([bytes[4], bytes[5]]).to_string(),
        ),
    ];
    if let Some(desc) = description(bytes) {
        let encoding = match &desc.codec {
            b"lpcm" if desc.flags & 1 != 0 => "Linear PCM (floating point)",
            b"lpcm" => "Linear PCM",
            b"ima4" => "Apple IMA4 ADPCM",
            b"alac" => "Apple Lossless (ALAC)",
            b"aac " => "AAC",
            b"ulaw" => "Mu-law",
            b"alaw" => "A-law",
            b".mp3" => "MP3",
            _ => "Other",
        };
        details.push(detail("Encoding", encoding.into()));
        details.push(detail(
            "Codec",
            String::from_utf8_lossy(&desc.codec).into_owned(),
        ));
        details.push(detail("Channels", desc.channels.to_string()));
        if desc.rate.is_finite() && desc.rate > 0.0 {
            details.push(detail("Sample rate", format!("{} Hz", desc.rate)));
        }
        if desc.bits > 0 {
            details.push(detail("Bits per sample", desc.bits.to_string()));
        }
        if &desc.codec == b"lpcm" {
            details.push(detail(
                "Byte order",
                if desc.flags & 2 != 0 {
                    "Little endian"
                } else {
                    "Big endian"
                }
                .into(),
            ));
        }
    }
    Some(FileFormatPreview {
        kind: "caf".into(),
        label: "CAF Audio".into(),
        details,
        media_path: Some(path.into()),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(crate) fn fixture(
        codec: &[u8; 4],
        flags: u32,
        bits: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut bytes = b"caff\0\x01\0\0desc".to_vec();
        bytes.extend_from_slice(&32i64.to_be_bytes());
        bytes.extend_from_slice(&8000f64.to_be_bytes());
        bytes.extend_from_slice(codec);
        for word in [flags, bytes_per_packet, frames_per_packet, 1, bits] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(payload.len() as i64 + 4).to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn detects_caf_by_header_and_reports_original_encoding() {
        let bytes = fixture(b"lpcm", 2, 16, 2, 1, &[0; 8]);
        let parsed = preview("extensionless", &bytes).unwrap();
        assert_eq!(parsed.kind, "caf");
        assert_eq!(parsed.media_path.as_deref(), Some("extensionless"));
        for (label, value) in [
            ("Channels", "1"),
            ("Sample rate", "8000 Hz"),
            ("Bits per sample", "16"),
            ("Byte order", "Little endian"),
        ] {
            assert!(parsed
                .details
                .iter()
                .any(|d| d.label == label && d.value == value));
        }
        let compressed =
            preview("recording.caf", &fixture(b"ima4", 0, 0, 34, 64, &[0; 34])).unwrap();
        assert!(compressed
            .details
            .iter()
            .any(|d| d.value == "Apple IMA4 ADPCM"));
        assert!(preview("fake.caf", b"not a CAF").is_none());
    }

    #[test]
    fn truncated_descriptions_never_panic_or_allocate_from_chunk_sizes() {
        let bytes = fixture(b"lpcm", 0, 16, 2, 1, &[0; 8]);
        for length in 0..bytes.len() {
            let _ = preview("partial.caf", &bytes[..length]);
        }
        let mut malformed = bytes[..52].to_vec();
        malformed[12..20].copy_from_slice(&i64::MAX.to_be_bytes());
        assert!(description(&malformed).is_none());
        assert_eq!(preview("partial.caf", &malformed).unwrap().kind, "caf");
    }
}
