use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    pub auto_start: bool,
    pub allow_semantic: bool,
    pub max_concurrent_requests: usize,
    pub timeout_seconds: u64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            port: 38473,
            auto_start: false,
            allow_semantic: true,
            max_concurrent_requests: 2,
            timeout_seconds: 120,
        }
    }
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.port < 1024
            || !(1..=4).contains(&self.max_concurrent_requests)
            || !(10..=300).contains(&self.timeout_seconds)
        {
            return Err("Use a port from 1024 to 65535, 1–4 concurrent requests, and a timeout from 10 to 300 seconds.".into());
        }
        Ok(())
    }
    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    pub config: Config,
    pub token: String,
}
pub(super) fn new_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
pub(super) async fn load(path: &Path) -> Result<Saved, String> {
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let saved: Saved = serde_json::from_slice(&bytes).map_err(|_| {
                "MCP settings file is invalid. Restore or remove mcp-settings.json to reset it."
                    .to_string()
            })?;
            saved.config.validate()?;
            if saved.token.len() != 64 || !saved.token.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Invalid MCP access token in settings.".into());
            }
            Ok(saved)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let saved = Saved {
                config: Config::default(),
                token: new_token(),
            };
            save(path, &saved).await?;
            Ok(saved)
        }
        Err(error) => Err(format!("Could not load MCP settings: {error}")),
    }
}
pub(super) async fn save(path: &Path, saved: &Saved) -> Result<(), String> {
    saved.config.validate()?;
    let parent = path.parent().ok_or("Invalid MCP settings location")?;
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|e| e.to_string())?;
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())?;
    tokio::fs::write(&temporary, bytes)
        .await
        .map_err(|e| format!("Could not write MCP settings: {e}"))?;
    tokio::fs::rename(&temporary, path)
        .await
        .map_err(|e| format!("Could not save MCP settings: {e}"))
}
