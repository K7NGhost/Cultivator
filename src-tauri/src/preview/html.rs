use super::{FileFormatDetail, FileFormatPreview};
use std::path::Path;

pub const MAX_HTML_PREVIEW_BYTES: usize = 2 * 1024 * 1024;

pub fn preview(path: &str, bytes: &[u8]) -> Option<FileFormatPreview> {
    let html_extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["html", "htm", "xhtml"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
    if !html_extension && !has_html_header(bytes) {
        return None;
    }
    Some(FileFormatPreview {
        kind: "html".to_string(),
        label: "HTML Document".to_string(),
        details: vec![FileFormatDetail {
            label: "Format".to_string(),
            value: "HTML".to_string(),
        }],
        media_path: Some(path.to_string()),
    })
}

fn has_html_header(bytes: &[u8]) -> bool {
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let big_endian = bytes[0] == 0xfe;
        let units = bytes[2..].chunks_exact(2).map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        });
        String::from_utf16_lossy(&units.collect::<Vec<_>>())
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let lower = text.to_ascii_lowercase();
    let mut start = lower.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    while start.starts_with("<!--") || start.starts_with("<?xml") {
        let terminator = if start.starts_with("<!--") {
            "-->"
        } else {
            "?>"
        };
        let Some(end) = start.find(terminator) else {
            return false;
        };
        start = start[end + terminator.len()..].trim_start();
    }
    ["<!doctype html", "<html"].iter().any(|prefix| {
        start.strip_prefix(prefix).is_some_and(|tail| {
            tail.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
        })
    })
}

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    // One extra byte lets the viewer report truncation without reading the full file.
    super::read_file_prefix(path, MAX_HTML_PREVIEW_BYTES + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_html_extensions_and_extensionless_documents() {
        for path in ["page.html", "page.HTM", "page.XHTML"] {
            assert_eq!(preview(path, b"<p>HTML fragment</p>").unwrap().kind, "html");
        }
        for content in [
            "\u{feff}  <!DOCTYPE html><html><body>Report</body></html>",
            "<!-- saved page -->\n<html lang=\"en\"><body>Report</body></html>",
            "<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\">Report</html>",
        ] {
            assert!(preview("saved-page.bin", content.as_bytes()).is_some());
        }
    }

    #[test]
    fn recognizes_utf16_headers_and_ignores_non_html_markup() {
        let mut utf16 = vec![0xff, 0xfe];
        for unit in "<html><body>Report</body></html>".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert!(preview("utf16.bin", &utf16).is_some());
        for bytes in [
            b"<htmlish>not HTML".as_slice(),
            b"<root>XML</root>",
            b"Log: <html>text",
            b"<!-- incomplete",
        ] {
            assert!(preview("other.bin", bytes).is_none());
        }
    }

    #[test]
    fn reads_a_bounded_prefix_for_large_html_documents() {
        let name = format!(
            "cultivator-html-preview-{}-{}.html",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, vec![b'A'; MAX_HTML_PREVIEW_BYTES + 128]).unwrap();
        let result = read(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(result.unwrap().len(), MAX_HTML_PREVIEW_BYTES + 1);
    }
}
