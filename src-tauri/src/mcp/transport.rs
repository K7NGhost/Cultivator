use super::{tools::CaseTools, Config};
use axum::Router;
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(super) fn router(config: Config, cancel: CancellationToken) -> Router {
    let handler = CaseTools::new(config.clone(), cancel.clone());
    let service = StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(65536)
            .with_allowed_hosts([
                format!("127.0.0.1:{}", config.port),
                format!("localhost:{}", config.port),
            ])
            .with_allowed_origins([
                format!("http://127.0.0.1:{}", config.port),
                format!("http://localhost:{}", config.port),
            ])
            .enforce_origin_validation()
            .with_cancellation_token(cancel),
    );
    Router::new().nest_service("/mcp", service)
}
