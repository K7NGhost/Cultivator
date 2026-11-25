use super::{tools::CaseTools, Config};
use axum::{
    extract::{Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct Access {
    digest: [u8; 32],
}
async fn authorize(State(access): State<Access>, request: Request, next: Next) -> Response {
    let provided = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let valid = provided.filter(|v| v.len() == 64).is_some_and(|token| {
        let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        digest
            .iter()
            .zip(access.digest)
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
    });
    if !valid {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer realm=\"Cultivator MCP\"")],
            "MCP access token required",
        )
            .into_response();
    }
    next.run(request).await
}

pub(super) fn router(config: Config, token: String, cancel: CancellationToken) -> Router {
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
    Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(
            Access {
                digest: Sha256::digest(token.as_bytes()).into(),
            },
            authorize,
        ))
}
