use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub(super) struct Source {
    pub path: PathBuf,
    pub version: String,
}
pub(super) struct Location {
    pub source: Source,
    pub node: i64,
}
pub(crate) fn is_virtual(path: &Path) -> bool {
    path.to_string_lossy().starts_with("zip://")
}
pub(crate) fn is_zip(path: &Path) -> bool {
    !is_virtual(path)
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        && !path.is_dir()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
impl Source {
    pub fn new(path: &Path) -> Result<Self, String> {
        let (size, modified, origin) = if let Some(file) = crate::evidence::indexed_metadata(path)?
        {
            let original = std::fs::metadata(&file.source).map_err(|e| e.to_string())?;
            (file.metadata.size, original.modified().ok(), original.len())
        } else {
            let metadata =
                std::fs::metadata(path).map_err(|e| format!("ZIP source unavailable: {e}"))?;
            if !metadata.is_file() {
                return Err("Select a ZIP file.".into());
            }
            (metadata.len(), metadata.modified().ok(), metadata.len())
        };
        let stamp = modified
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|t| t.as_nanos());
        let version = format!(
            "{:x}",
            Sha256::digest(format!(
                "zip-tree-v2:{}:{size}:{origin}:{stamp:?}",
                path.to_string_lossy()
            ))
        );
        Ok(Self {
            path: path.to_owned(),
            version,
        })
    }
    pub fn uri(&self, node: i64, name: &str) -> String {
        // The final component is display-only. Lookup always uses the indexed node ID.
        let name = name.replace(['/', '\\', '?', '#', '\0'], "_");
        format!(
            "zip://{}/{}/{node}/{name}",
            hex(self.path.to_string_lossy().as_bytes()),
            self.version
        )
    }
    pub fn validate(&self) -> Result<(), String> {
        if Self::new(&self.path)?.version != self.version {
            return Err(
                "ZIP changed since it was indexed. Reopen the archive to refresh its tree.".into(),
            );
        }
        Ok(())
    }
}
pub(super) fn locate(path: &Path) -> Result<Option<Location>, String> {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix("zip://") else {
        return Ok(None);
    };
    let mut parts = rest.splitn(4, '/');
    let encoded = parts.next().ok_or("Invalid ZIP path")?;
    if encoded.len() > 65536
        || !encoded.len().is_multiple_of(2)
        || !encoded.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid ZIP source path.".into());
    }
    let decoded = (0..encoded.len())
        .step_by(2)
        .map(|n| {
            u8::from_str_radix(&encoded[n..n + 2], 16)
                .map_err(|_| "Invalid ZIP source encoding".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let original = String::from_utf8(decoded).map_err(|_| "Invalid ZIP source name")?;
    if original.starts_with("zip://") {
        return Err("Nested ZIP browsing is not supported.".into());
    }
    let source = Source::new(Path::new(&original))?;
    if parts.next() != Some(source.version.as_str()) {
        return Err(
            "ZIP changed since it was indexed. Reopen the archive to refresh its tree.".into(),
        );
    }
    let node: i64 = parts
        .next()
        .ok_or("Missing ZIP node")?
        .parse()
        .map_err(|_| "Invalid ZIP node")?;
    if node < 0 {
        return Err("Invalid ZIP node".into());
    }
    Ok(Some(Location { source, node }))
}
