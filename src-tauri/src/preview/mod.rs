use serde::Serialize;
use std::path::Path;

pub mod audio;
pub mod audio_playback;
pub mod caf;
pub mod hex;
pub mod html;
pub mod image;
pub mod strings;
pub mod text;
pub mod video;
mod video_integrity;
mod video_segments;

pub use text::{
    open as open_text_preview_impl, preview as read_text_preview_impl,
    read_lines as read_text_preview_lines_impl,
};

const MAX_FILE_FORMAT_PREVIEW_BYTES: usize = 64 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFormatPreview {
    pub kind: String,
    pub label: String,
    pub details: Vec<FileFormatDetail>,
    pub media_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFormatDetail {
    pub label: String,
    pub value: String,
}

pub async fn file_format_preview(path: String) -> Result<Option<FileFormatPreview>, String> {
    let bytes = read_file_prefix(Path::new(&path), MAX_FILE_FORMAT_PREVIEW_BYTES)?;

    if bytes.starts_with(b"SQLite format 3\0") {
        return Ok(Some(strings::sqlite_file_format_preview(&bytes)));
    }

    if let Some(image_preview) = image::preview(&path, &bytes) {
        return Ok(Some(image_preview));
    }

    if let Some(video_preview) = video::preview(&path, &bytes) {
        return Ok(Some(video_preview));
    }

    if let Some(audio_preview) = audio::preview(&path, &bytes) {
        return Ok(Some(audio_preview));
    }

    if let Some(caf_preview) = caf::preview(&path, &bytes) {
        return Ok(Some(caf_preview));
    }

    if let Some(html_preview) = html::preview(&path, &bytes) {
        return Ok(Some(html_preview));
    }

    Ok(None)
}

pub(crate) fn read_file_prefix(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    crate::evidence::read_prefix(path, max_bytes)
}
