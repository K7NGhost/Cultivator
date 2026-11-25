//! Optional local MCP adapter. Case operations remain in their feature services.
mod settings;
#[cfg(test)]
mod tests;
mod tools;
mod transport;

use serde::Serialize;
pub use settings::Config;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::Manager;
use tokio_util::sync::CancellationToken;

struct Running {
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
    error: Arc<Mutex<Option<String>>>,
}
struct Control {
    path: Option<PathBuf>,
    saved: settings::Saved,
    running: Option<Running>,
    error: Option<String>,
}
impl Default for Control {
    fn default() -> Self {
        Self {
            path: None,
            saved: settings::Saved {
                config: Config::default(),
                token: String::new(),
            },
            running: None,
            error: None,
        }
    }
}
#[derive(Default)]
pub struct Service {
    control: tokio::sync::Mutex<Control>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    initialized: bool,
    running: bool,
    config: Config,
    endpoint: String,
    token: String,
    database: Option<String>,
    error: Option<String>,
}
impl Control {
    fn status(&self) -> Status {
        let failure = self
            .running
            .as_ref()
            .and_then(|r| r.error.lock().ok().and_then(|e| e.clone()));
        Status {
            initialized: self.path.is_some(),
            running: self.running.as_ref().is_some_and(|r| !r.task.is_finished()),
            config: self.saved.config.clone(),
            endpoint: self.saved.config.endpoint(),
            token: self.saved.token.clone(),
            database: crate::indexing::case_indexer_status().database,
            error: failure.or_else(|| self.error.clone()),
        }
    }
    async fn stop(&mut self) {
        if let Some(mut running) = self.running.take() {
            running.cancel.cancel();
            if tokio::time::timeout(Duration::from_secs(2), &mut running.task)
                .await
                .is_err()
            {
                running.task.abort();
                let _ = running.task.await;
            }
        }
    }
    async fn start(&mut self) -> Result<(), String> {
        if self.path.is_none() {
            return Err("MCP settings are not initialized yet.".into());
        }
        if self.running.as_ref().is_some_and(|r| !r.task.is_finished()) {
            return Ok(());
        }
        self.stop().await;
        let listener =
            tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, self.saved.config.port))
                .await
                .map_err(|e| {
                    format!(
                        "Could not start MCP on port {}: {e}",
                        self.saved.config.port
                    )
                })?;
        let cancel = CancellationToken::new();
        let router = transport::router(
            self.saved.config.clone(),
            self.saved.token.clone(),
            cancel.clone(),
        );
        let error = Arc::new(Mutex::new(None));
        let failure = error.clone();
        let shutdown = cancel.clone();
        let task = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, router)
                .with_graceful_shutdown(shutdown.cancelled_owned())
                .await
            {
                if let Ok(mut saved) = failure.lock() {
                    *saved = Some(format!("MCP server stopped: {error}"));
                }
            }
        });
        self.running = Some(Running {
            cancel,
            task,
            error,
        });
        self.error = None;
        Ok(())
    }
}
impl Service {
    pub async fn initialize(&self, app: &tauri::AppHandle) {
        let mut control = self.control.lock().await;
        let loaded = async {
            let path = app
                .path()
                .app_data_dir()
                .map_err(|e| e.to_string())?
                .join("mcp-settings.json");
            let saved = settings::load(&path).await?;
            control.path = Some(path);
            control.saved = saved;
            if control.saved.config.auto_start {
                control.start().await?;
            }
            Ok::<_, String>(())
        }
        .await;
        if let Err(error) = loaded {
            control.error = Some(error);
        }
    }
}

#[tauri::command]
pub async fn mcp_status(service: tauri::State<'_, Service>) -> Result<Status, String> {
    Ok(service.control.lock().await.status())
}
#[tauri::command]
pub async fn mcp_start(service: tauri::State<'_, Service>) -> Result<Status, String> {
    let mut control = service.control.lock().await;
    if let Err(error) = control.start().await {
        control.error = Some(error.clone());
        return Err(error);
    }
    Ok(control.status())
}
#[tauri::command]
pub async fn mcp_stop(service: tauri::State<'_, Service>) -> Result<Status, String> {
    let mut control = service.control.lock().await;
    control.stop().await;
    control.error = None;
    Ok(control.status())
}
#[tauri::command]
pub async fn mcp_save_settings(
    service: tauri::State<'_, Service>,
    config: Config,
) -> Result<Status, String> {
    config.validate()?;
    let mut control = service.control.lock().await;
    let path = control
        .path
        .clone()
        .ok_or("MCP settings are not initialized yet")?;
    let next = settings::Saved {
        config,
        token: control.saved.token.clone(),
    };
    settings::save(&path, &next).await?;
    let restart = control.status().running;
    control.stop().await;
    control.saved = next;
    control.error = None;
    if restart {
        if let Err(error) = control.start().await {
            control.error = Some(error.clone());
            return Err(error);
        }
    }
    Ok(control.status())
}
#[tauri::command]
pub async fn mcp_rotate_token(service: tauri::State<'_, Service>) -> Result<Status, String> {
    let mut control = service.control.lock().await;
    let path = control
        .path
        .clone()
        .ok_or("MCP settings are not initialized yet")?;
    let next = settings::Saved {
        config: control.saved.config.clone(),
        token: settings::new_token(),
    };
    settings::save(&path, &next).await?;
    let restart = control.status().running;
    control.stop().await;
    control.saved = next;
    if restart {
        if let Err(error) = control.start().await {
            control.error = Some(error.clone());
            return Err(error);
        }
    }
    Ok(control.status())
}
