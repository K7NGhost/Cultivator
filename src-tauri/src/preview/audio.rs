use super::{FileFormatDetail, FileFormatPreview};

pub fn preview(path: &str, bytes: &[u8]) -> Option<FileFormatPreview> {
    if bytes.len() < 12 || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let big_endian = match &bytes[..4] {
        b"RIFF" | b"RF64" => false,
        b"RIFX" => true,
        _ => return None,
    };
    let u16_at = |value: &[u8]| {
        let pair = [value[0], value[1]];
        if big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    };
    let u32_at = |value: &[u8]| {
        let word = [value[0], value[1], value[2], value[3]];
        if big_endian {
            u32::from_be_bytes(word)
        } else {
            u32::from_le_bytes(word)
        }
    };
    let detail = |label: &str, value: String| FileFormatDetail {
        label: label.to_string(),
        value,
    };
    let mut details = vec![detail(
        "Container",
        format!("{}/WAVE", String::from_utf8_lossy(&bytes[..4])),
    )];
    let mut offset = 12usize;
    let mut byte_rate = None;
    let mut data_size = None;
    let mut rf64_data_size = None;
    let mut has_format = false;
    while let Some(header) = bytes.get(offset..offset.saturating_add(8)) {
        let size = u32_at(&header[4..8]) as usize;
        let start = offset + 8;
        if &header[..4] == b"data" {
            data_size = if &bytes[..4] == b"RF64" && size == u32::MAX as usize {
                rf64_data_size
            } else {
                Some(size as u64)
            };
        }
        let Some(end) = start.checked_add(size) else {
            break;
        };
        let Some(chunk) = bytes.get(start..end) else {
            // The preview reads only a bounded prefix, never the full audio.
            break;
        };
        if &header[..4] == b"ds64" && &bytes[..4] == b"RF64" && chunk.len() >= 16 {
            rf64_data_size = Some(u64::from_le_bytes(chunk[8..16].try_into().ok()?));
        }
        if &header[..4] == b"fmt " && chunk.len() >= 16 && !has_format {
            has_format = true;
            let tag = u16_at(&chunk[..2]);
            let codec = if tag == 0xfffe
                && !big_endian
                && chunk.len() >= 40
                && chunk[26..40] == [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]
            {
                u16_at(&chunk[24..26])
            } else {
                tag
            };
            let encoding = match codec {
                1 => "PCM".to_string(),
                2 => "Microsoft ADPCM".to_string(),
                3 => "IEEE float".to_string(),
                6 => "A-law".to_string(),
                7 => "Mu-law".to_string(),
                17 => "IMA ADPCM".to_string(),
                0xfffe => "WAVE extensible".to_string(),
                _ => format!("Format 0x{codec:04X}"),
            };
            details.push(detail("Encoding", encoding));
            details.push(detail("Channels", u16_at(&chunk[2..4]).to_string()));
            details.push(detail(
                "Sample rate",
                format!("{} Hz", u32_at(&chunk[4..8])),
            ));
            details.push(detail(
                "Bits per sample",
                u16_at(&chunk[14..16]).to_string(),
            ));
            byte_rate = Some(u32_at(&chunk[8..12]));
        }
        let Some(next) = end.checked_add(size % 2) else {
            break;
        };
        offset = next;
    }
    if let (Some(size), Some(rate)) = (data_size, byte_rate.filter(|rate| *rate > 0)) {
        details.push(detail(
            "Declared duration",
            format!("{:.2} s", size as f64 / f64::from(rate)),
        ));
    }
    Some(FileFormatPreview {
        kind: "wav".to_string(),
        label: "WAV Audio".to_string(),
        details,
        media_path: Some(path.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav() -> Vec<u8> {
        let mut bytes = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&44100u32.to_le_bytes());
        bytes.extend_from_slice(&176400u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&176400u32.to_le_bytes());
        bytes
    }

    #[test]
    fn detects_audio_by_signature_and_reads_metadata_without_loading_samples() {
        let preview = preview("recording.bin", &wav()).unwrap();
        assert_eq!(preview.kind, "wav");
        assert_eq!(preview.media_path.as_deref(), Some("recording.bin"));
        for (label, value) in [
            ("Encoding", "PCM"),
            ("Channels", "2"),
            ("Sample rate", "44100 Hz"),
            ("Bits per sample", "16"),
            ("Declared duration", "1.00 s"),
        ] {
            assert!(preview
                .details
                .iter()
                .any(|d| d.label == label && d.value == value));
        }
    }

    #[test]
    fn skips_padded_metadata_chunks_before_the_format_chunk() {
        let original = wav();
        let mut bytes = original[..12].to_vec();
        bytes.extend_from_slice(b"JUNK\x03\x00\x00\x00abc\x00");
        bytes.extend_from_slice(&original[12..]);
        let parsed = preview("recording.wav", &bytes).unwrap();
        assert!(parsed
            .details
            .iter()
            .any(|d| d.label == "Encoding" && d.value == "PCM"));
    }

    #[test]
    fn rejects_other_riff_containers_and_handles_truncated_chunks() {
        assert!(preview("fake.wav", b"RIFF\x00\x00\x00\x00AVI ").is_none());
        let bytes = wav();
        for length in 0..bytes.len() {
            let parsed = preview("partial.wav", &bytes[..length]);
            if length < 12 {
                assert!(parsed.is_none());
            }
        }
        let mut oversized = bytes[..12].to_vec();
        oversized.extend_from_slice(b"JUNK\xff\xff\xff\xff");
        assert!(preview("bounded.wav", &oversized).is_some());
    }

    #[test]
    fn reads_big_endian_wave_metadata() {
        let mut bytes = b"RIFX\x00\x00\x00\x24WAVEfmt \x00\x00\x00\x10".to_vec();
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&48000u32.to_be_bytes());
        bytes.extend_from_slice(&96000u32.to_be_bytes());
        bytes.extend_from_slice(&2u16.to_be_bytes());
        bytes.extend_from_slice(&16u16.to_be_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&96000u32.to_be_bytes());
        let parsed = preview("big-endian.wav", &bytes).unwrap();
        assert!(parsed
            .details
            .iter()
            .any(|d| d.label == "Sample rate" && d.value == "48000 Hz"));
        assert!(parsed
            .details
            .iter()
            .any(|d| d.label == "Declared duration" && d.value == "1.00 s"));
    }

    #[test]
    fn reads_rf64_sample_size_without_reading_large_audio_payloads() {
        let mut bytes = b"RF64\xff\xff\xff\xffWAVEds64\x1c\x00\x00\x00".to_vec();
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes.extend_from_slice(&176400u64.to_le_bytes());
        bytes.extend_from_slice(&44100u64.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let mut rest = wav()[12..].to_vec();
        let end = rest.len();
        rest[end - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&rest);
        let parsed = preview("large.wav", &bytes).unwrap();
        assert!(parsed
            .details
            .iter()
            .any(|d| d.label == "Declared duration" && d.value == "1.00 s"));
    }

    #[test]
    fn identifies_extensible_pcm_and_preserves_unknown_subformat_guids() {
        let original = wav();
        let mut bytes = original[..36].to_vec();
        bytes[16..20].copy_from_slice(&40u32.to_le_bytes());
        bytes[20..22].copy_from_slice(&0xfffeu16.to_le_bytes());
        bytes.extend_from_slice(&22u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&[
            1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71,
        ]);
        bytes.extend_from_slice(&original[36..]);
        let parsed = preview("extensible.wav", &bytes).unwrap();
        assert!(parsed
            .details
            .iter()
            .any(|d| d.label == "Encoding" && d.value == "PCM"));
        bytes[59] = 0;
        let unknown = preview("custom.wav", &bytes).unwrap();
        assert!(unknown
            .details
            .iter()
            .any(|d| d.label == "Encoding" && d.value == "WAVE extensible"));
    }
}
