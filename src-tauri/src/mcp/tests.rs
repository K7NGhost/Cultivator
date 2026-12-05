use super::*;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn post(
    router: &Router,
    token: Option<&str>,
    host: &str,
    origin: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let version = body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"]
        .as_str()
        .unwrap_or("2025-11-25");
    let mut request = Request::post("/mcp")
        .header("host", host)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", version);
    if version == "2026-07-28" {
        request = request.header("mcp-method", body["method"].as_str().unwrap());
    }
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if let Some(origin) = origin {
        request = request.header("origin", origin);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)})),
    )
}
fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
}

#[test]
fn streamable_http_works_without_authentication_and_keeps_origin_protection() {
    let _case_lock = crate::indexing::CASE_TEST_LOCK.lock().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
    let router = transport::router(Config::default(), CancellationToken::new());
    let initialize = rpc(
        "initialize",
        json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
    );
    assert_eq!(
        post(&router, None, "127.0.0.1:38473", None, initialize.clone())
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        post(
            &router,
            Some(&"0".repeat(64)),
            "127.0.0.1:38473",
            None,
            initialize.clone()
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        post(
            &router,
            None,
            "evil.example:38473",
            None,
            initialize.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(
            &router,
            None,
            "127.0.0.1:38473",
            Some("https://evil.example"),
            initialize.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, data) = post(&router, None, "127.0.0.1:38473", None, initialize).await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(data["result"]["serverInfo"]["name"], "cultivator");
    assert!(data["result"]["capabilities"]["tools"].is_object());
    assert_eq!(
        post(
            &router,
            None,
            "127.0.0.1:38473",
            None,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    let (status, modern) = post(
        &router,
        None,
        "127.0.0.1:38473",
        None,
        rpc(
            "tools/list",
            json!({"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{modern}");
    assert_eq!(modern["result"]["tools"].as_array().unwrap().len(), 22);
    let (status, data) = post(
        &router,
        None,
        "localhost:38473",
        Some("http://localhost:38473"),
        rpc("tools/list", json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(data["result"]["tools"].as_array().unwrap().len(), 22);
    let (status, data) = post(
        &router,
        None,
        "localhost:38473",
        None,
        rpc("tools/call", json!({"name":"case_status","arguments":{}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(data["result"]["isError"], false, "{data}");
    let (_, data) = post(
        &router,
        None,
        "localhost:38473",
        None,
        rpc(
            "tools/call",
            json!({"name":"case_status","arguments":{"database":"C:/other/case.sqlite"}}),
        ),
    )
    .await;
    assert_eq!(data["result"]["isError"], true);
    let (_, data) = post(
        &router,
        None,
        "localhost:38473",
        None,
        rpc("tools/call", json!({"name":"delete_case","arguments":{}})),
    )
    .await;
    assert_eq!(data["result"]["isError"], true);
    let oversized = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"case_status","arguments":{"query":"a".repeat(70000)}}});
    assert_eq!(
        post(&router, None, "localhost:38473", None, oversized)
            .await
            .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    });
}

#[tokio::test]
async fn configuration_is_persisted_without_tokens_and_invalid_values_are_rejected() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("mcp-settings.json");
    let first = settings::load(&path).await.unwrap();
    assert!(!first.config.auto_start);
    let stored: Value = serde_json::from_slice(&tokio::fs::read(&path).await.unwrap()).unwrap();
    assert!(stored.get("token").is_none());
    let second = settings::load(&path).await.unwrap();
    assert_eq!(first.config, second.config);
    let next = settings::Saved {
        config: Config {
            auto_start: true,
            port: 40001,
            allow_semantic: false,
            ..Config::default()
        },
    };
    settings::save(&path, &next).await.unwrap();
    let loaded = settings::load(&path).await.unwrap();
    assert_eq!(loaded.config, next.config);
    assert!(Config {
        port: 0,
        ..Config::default()
    }
    .validate()
    .is_err());
    assert!(Config {
        max_concurrent_requests: 100,
        ..Config::default()
    }
    .validate()
    .is_err());
    assert!(Config {
        timeout_seconds: 0,
        ..Config::default()
    }
    .validate()
    .is_err());
    tokio::fs::write(&path, b"invalid settings").await.unwrap();
    assert!(settings::load(&path).await.is_err());
}

#[tokio::test]
async fn legacy_token_is_discarded_while_saved_preferences_are_preserved() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("mcp-settings.json");
    let config = Config {
        port: 40001,
        auto_start: true,
        ..Config::default()
    };
    // Even an invalid legacy token must not prevent startup after this migration.
    tokio::fs::write(
        &path,
        serde_json::to_vec(&json!({"config":config,"token":"obsolete"})).unwrap(),
    )
    .await
    .unwrap();
    let loaded = settings::load(&path).await.unwrap();
    assert_eq!(loaded.config, config);
    let stored: Value = serde_json::from_slice(&tokio::fs::read(&path).await.unwrap()).unwrap();
    assert!(stored.get("token").is_none());
    assert_eq!(stored["config"]["autoStart"], true);
    assert_eq!(stored["config"]["port"], 40001);
}

#[tokio::test]
async fn lifecycle_starts_stops_restarts_and_reports_occupied_ports() {
    let folder = tempfile::tempdir().unwrap();
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = occupied.local_addr().unwrap().port();
    let mut control = Control {
        path: Some(folder.path().join("settings.json")),
        saved: settings::Saved {
            config: Config {
                port,
                ..Config::default()
            },
        },
        ..Control::default()
    };
    assert!(control
        .start()
        .await
        .unwrap_err()
        .contains("Could not start MCP"));
    assert!(!control.status().running);
    drop(occupied);
    control.start().await.unwrap();
    assert!(control.status().running);
    assert!(
        tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .is_ok()
    );
    control.start().await.unwrap();
    control.stop().await;
    assert!(!control.status().running);
    assert!(
        tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
    control.start().await.unwrap();
    control.stop().await;
}

#[test]
fn tools_reuse_case_services_and_reject_stale_scopes_and_disabled_semantic_access() {
    let _case_lock = crate::indexing::CASE_TEST_LOCK.lock().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        use crate::indexing::{configure_case_indexer, Mode, Options};
        let options = Options { mode: Mode::Manual, ..Options::default() };
        configure_case_indexer(None, options.clone()).unwrap();
        let handler = tools::CaseTools::new(Config::default(), CancellationToken::new());
        let invoke = |name: &str, args: Value| { let handler = handler.clone(); let name = name.to_owned(); async move { handler.execute(&name, args, CancellationToken::new()).await } };
        let status = invoke("case_status", json!({})).await.unwrap();
        assert!(status["caseId"].is_null());
        assert!(invoke("list_artifacts", json!({"caseId":"stale"})).await.is_err());
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("case.sqlite").to_string_lossy().into_owned();
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path).create_if_missing(true)).await.unwrap();
        sqlx::raw_sql("CREATE TABLE plugin_jobs(id TEXT PRIMARY KEY,datasource_id TEXT,plugin_id TEXT,status TEXT,started_at TEXT); CREATE TABLE plugin_results(id TEXT PRIMARY KEY,job_id TEXT,plugin_id TEXT,datasource_id TEXT,file_path TEXT,result_kind TEXT,label TEXT,payload TEXT,created_at TEXT); INSERT INTO plugin_jobs VALUES('job','phone','parser','complete','2026');").execute(&pool).await.unwrap();
        let payload = json!({"kind":"custom_table","table":{"name":"Messages","columns":[{"key":"message","label":"Message"},{"key":"zone","label":"Provisioning Zone"}],"rows":[{"message":"Antiques code TESTCODE"}]}});
        sqlx::query("INSERT INTO plugin_results VALUES('record','job','parser','phone','/messages.db','custom_table','Messages',?,'2026')").bind(payload.to_string()).execute(&pool).await.unwrap();
        configure_case_indexer(Some(path.clone()), options.clone()).unwrap();
        let current = invoke("case_status", json!({})).await.unwrap();
        let id = current["caseId"].as_str().unwrap();
        assert_eq!(current["collections"]["parsedArtifacts"]["discoveryScanRequired"],false);
        let coverage=invoke("get_evidence_coverage",json!({"caseId":id})).await.unwrap();
        assert_eq!(coverage["data"]["files"],0);assert_eq!(coverage["data"]["isArtifactCatalog"],false);assert_eq!(coverage["data"]["scanRequiredForFileInspection"],false);
        let source=folder.path().join("source-cache.bin");std::fs::write(&source,b"Useful binary source string").unwrap();
        let index_root=crate::indexing::engine_root(std::path::Path::new(&path));std::fs::create_dir_all(&index_root).unwrap();
        let inventory=sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(index_root.join("checkpoints.sqlite")).create_if_missing(true)).await.unwrap();
        sqlx::query("CREATE TABLE items(stage INTEGER,key TEXT,source TEXT,size INTEGER,fingerprint TEXT,data TEXT)").execute(&inventory).await.unwrap();
        sqlx::query("INSERT INTO items VALUES(0,?,?,27,'v1','{}')").bind(source.to_str().unwrap()).bind(source.to_str().unwrap()).execute(&inventory).await.unwrap();
        let found=invoke("search_files",json!({"caseId":id,"query":"source-cache"})).await.unwrap();assert_eq!(found["data"]["files"][0]["path"],source.to_str().unwrap());
        let raw=invoke("read_file",json!({"caseId":id,"path":source.to_str().unwrap(),"length":27})).await.unwrap();assert_eq!(raw["data"]["utf8"],"Useful binary source string");
        let strings=invoke("extract_file_strings",json!({"caseId":id,"path":source.to_str().unwrap(),"length":27})).await.unwrap();assert_eq!(strings["data"]["collection"],"source_string_observations");assert!(strings["data"].get("profile").is_none());assert!(strings["data"]["strings"].as_array().unwrap().iter().any(|s|s["text"]=="Useful binary source string"));
        assert!(invoke("read_file",json!({"caseId":id,"path":path})).await.is_err());
        assert_eq!(invoke("get_evidence_coverage",json!({"caseId":id})).await.unwrap()["data"]["files"],0,"Inspecting source bytes does not require or fabricate saved discovery inventory");
        inventory.close().await;

        let catalog = invoke("list_artifacts", json!({"caseId":id,"query":"messages","limit":1})).await.unwrap();
        assert_eq!(catalog["data"]["total"], 1);
        assert_eq!(catalog["data"]["items"][0]["id"], "record");
        let fields = invoke("list_artifacts", json!({"caseId":id,"query":"Provisioning Zone","limit":1})).await.unwrap();
        assert_eq!(fields["data"]["items"][0]["id"], "record");
        let chunk = invoke("read_artifact", json!({"caseId":id,"artifactId":"record"})).await.unwrap();
        assert_eq!(chunk["data"]["text"], payload.to_string());
        assert_eq!(chunk["data"]["artifactId"], "record");
        let search = invoke("search_index", json!({"caseId":id,"query":"antiques"})).await.unwrap();
        assert_eq!(search["data"]["ready"], false);
        let evidence = invoke("retrieve_evidence", json!({"caseId":id,"query":"Find \"record\"","stage":1})).await.unwrap();
        assert_eq!(evidence["data"]["sources"][0]["artifactId"], "record");
        assert_eq!(evidence["data"]["sources"][0]["id"], "E1");
        assert_eq!(evidence["data"]["sources"][0]["source"], "/messages.db");
        assert!(invoke("search_semantic", json!({"caseId":id,"query":"antiques","limit":101})).await.is_err());
        let restricted = tools::CaseTools::new(Config { allow_semantic: false, ..Config::default() }, CancellationToken::new());
        assert_eq!(restricted.definitions().len(), 21);
        assert!(restricted.execute("search_semantic", json!({"caseId":id,"query":"antiques"}), CancellationToken::new()).await.is_err());
        assert!(restricted.execute("retrieve_evidence", json!({"caseId":id,"query":"antiques","semantic":true}), CancellationToken::new()).await.is_err());
        configure_case_indexer(None, options.clone()).unwrap();
        configure_case_indexer(Some(path.clone()), options.clone()).unwrap();
        assert!(invoke("read_artifact", json!({"caseId":id,"artifactId":"record"})).await.unwrap_err().contains("stale"));
        configure_case_indexer(None, options).unwrap();
        pool.close().await;
    });
}
