use super::{FileFormatDetail, FileFormatPreview};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoIntegrity {
    available_bytes: u64,
    expected_bytes: u64,
}

#[tauri::command]
pub async fn prepare_video_preview(
    app: tauri::AppHandle,
    path: String,
    archive_path: Option<String>,
    archive_member: Option<String>,
) -> Result<VideoPreview, String> {
    use tauri::Manager;
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("video-previews");
    tokio::task::spawn_blocking(move || {
        let mut preview = VideoPreview {
            path,
            incomplete: None,
            segments: Vec::new(),
            notice: None,
        };
        let inspect = |path: &str| -> Result<Option<VideoIntegrity>, String> {
            let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
            super::video_integrity::incomplete_mp4_size(&mut file)
                .map(|result| {
                    result.map(|(available_bytes, expected_bytes)| VideoIntegrity {
                        available_bytes,
                        expected_bytes,
                    })
                })
                .map_err(|e| e.to_string())
        };
        preview.incomplete = inspect(&preview.path)?;
        if preview.incomplete.is_some() {
            if let (Some(archive), Some(member)) = (archive_path, archive_member) {
                match super::video_segments::assemble_zip(
                    std::path::Path::new(&preview.path),
                    std::path::Path::new(&archive),
                    &member,
                    &cache,
                ) {
                    Ok(Some((path, segments))) => {
                        preview.path = path.to_string_lossy().into_owned();
                        preview.segments = segments;
                        preview.incomplete = inspect(&preview.path)?;
                    }
                    Ok(None) => {}
                    Err(error) => preview.notice = Some(error),
                }
            }
        }
        Ok(preview)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPreview {
    path: String,
    incomplete: Option<VideoIntegrity>,
    segments: Vec<String>,
    notice: Option<String>,
}

pub fn preview(path: &str, bytes: &[u8]) -> Option<FileFormatPreview> {
    let brand = mp4_major_brand(bytes)?;

    Some(FileFormatPreview {
        kind: "mp4".to_string(),
        label: "MP4 Video".to_string(),
        details: vec![
            FileFormatDetail {
                label: "Container".to_string(),
                value: "ISO Base Media / MP4".to_string(),
            },
            FileFormatDetail {
                label: "Major brand".to_string(),
                value: brand,
            },
        ],
        media_path: Some(path.to_string()),
    })
}

fn mp4_major_brand(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return None;
    }

    let brand = &bytes[8..12];

    Some(String::from_utf8_lossy(brand).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mp4_file_type_box() {
        let preview =
            preview("sample.mp4", b"\0\0\0\x18ftypisom\0\0\0\0").expect("expected mp4 preview");

        assert_eq!(preview.kind, "mp4");
        assert_eq!(preview.media_path.as_deref(), Some("sample.mp4"));
    }

    #[test]
    fn ignores_non_mp4_bytes() {
        assert!(preview("sample.bin", b"not an mp4").is_none());
    }
}
