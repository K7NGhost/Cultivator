use super::*;
static SCAN_TEST_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[test]
fn source_paths_match_components() {
    assert!(contains("/case/a", "/case/a/file"));
    assert!(!contains("/case/a", "/case/ab/file"));
    assert_eq!(id("same"), id("same"));
}
#[tokio::test]
async fn discovers_sqlite_preserves_evidence_and_review_with_honest_coverage() {
    let _serial = SCAN_TEST_GATE.lock().await;
    let root = tempfile::tempdir().unwrap();
    let case = root.path().join("case.sqlite");
    std::fs::File::create(&case).unwrap();
    let database = case.to_str().unwrap().to_string();
    let pool = crate::plugins::open_case_database(&database).await.unwrap();
    sqlx::raw_sql("CREATE TABLE data_sources(id TEXT,path TEXT);CREATE TABLE plugin_jobs(id TEXT,datasource_id TEXT,plugin_id TEXT,status TEXT,started_at TEXT);CREATE TABLE plugin_results(id TEXT,job_id TEXT,file_path TEXT,payload TEXT);").execute(&pool).await.unwrap();
    let source = root.path().join("source.no_extension");
    let mut evidence = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&source)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    sqlx::raw_sql("CREATE TABLE connections(id INTEGER PRIMARY KEY,device TEXT,event_time INTEGER);CREATE TABLE ignored_messages(sender TEXT,message TEXT);").execute(&mut evidence).await.unwrap();
    evidence.close().await.unwrap();
    let before = std::fs::read(&source).unwrap();
    sqlx::query("INSERT INTO data_sources VALUES('s',?)")
        .bind(root.path().to_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO plugin_jobs VALUES('j','s','p','complete','2026')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO plugin_results VALUES('r','j',?,?)")
        .bind(source.to_str().unwrap())
        .bind(r#"{"discoveryProvenance":{"tables":["connections"]}}"#)
        .execute(&pool)
        .await
        .unwrap();
    let ledger = crate::indexing::engine_root(&case);
    std::fs::create_dir_all(&ledger).unwrap();
    let mut index = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(ledger.join("checkpoints.sqlite"))
            .create_if_missing(true),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TABLE items(stage INTEGER,key TEXT,source TEXT,size INTEGER,fingerprint TEXT,data TEXT)",
    )
    .execute(&mut index)
    .await
    .unwrap();
    sqlx::query("INSERT INTO items VALUES(0,?,?,?,'revision1','{}')")
        .bind(source.to_str().unwrap())
        .bind(source.to_str().unwrap())
        .bind(before.len() as i64)
        .execute(&mut index)
        .await
        .unwrap();
    index.close().await.unwrap();
    let pass = discovery_scan(database.clone()).await.unwrap();
    assert!(pass.done);
    assert_eq!(pass.processed, 1);
    let dashboard = discovery_dashboard(database.clone(), None).await.unwrap();
    assert_eq!(dashboard.databases, 1);
    assert_eq!(dashboard.inspected, 1);
    assert_eq!(dashboard.rows.len(), 2);
    let covered = dashboard
        .rows
        .iter()
        .find(|r| r.table_name == "connections")
        .unwrap();
    assert_eq!(covered.coverage, "Partially covered");
    assert!(covered.columns.iter().any(|c| c.name == "device"));
    let candidate = dashboard
        .rows
        .iter()
        .find(|r| r.table_name == "ignored_messages")
        .unwrap();
    assert_eq!(candidate.coverage, "Coverage unknown");
    discovery_review(database.clone(), candidate.id.clone(), "Rejected".into())
        .await
        .unwrap();
    discovery_scan(database.clone()).await.unwrap();
    assert_eq!(
        discovery_dashboard(database.clone(), None)
            .await
            .unwrap()
            .rows
            .iter()
            .find(|r| r.id == candidate.id)
            .unwrap()
            .status,
        "Rejected"
    );
    assert!(
        discovery_review(database.clone(), candidate.id.clone(), "Verified".into())
            .await
            .is_err()
    );
    assert!(
        discovery_review(database.clone(), "missing".into(), "Accepted".into())
            .await
            .is_err()
    );
    let sampled = research::discovery_sample(database.clone(), candidate.id.clone())
        .await
        .unwrap();
    assert!(sampled["records"].is_array());
    let profile = research::discovery_profile(database.clone(), candidate.file_id.clone())
        .await
        .unwrap();
    assert_eq!(profile["profile"]["format"], "SQLite");
    assert!(
        research::discovery_bytes(database.clone(), candidate.file_id.clone(), 0, 5000)
            .await
            .is_err()
    );
    let hypothesis = research::discovery_hypothesis(
        database.clone(),
        candidate.id.clone(),
        "Messages may be communication records".into(),
        vec!["Source schema includes sender".into()],
        vec![],
        vec!["Could be drafts".into()],
        vec!["Controlled sent-message experiment".into()],
    )
    .await
    .unwrap();
    assert!(!hypothesis.is_empty());
    sqlx::query("DELETE FROM items WHERE stage=0")
        .execute(
            &mut sqlx::SqliteConnection::connect_with(
                &sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(crate::indexing::engine_root(&case).join("checkpoints.sqlite")),
            )
            .await
            .unwrap(),
        )
        .await
        .unwrap();
    discovery_scan(database.clone()).await.unwrap();
    assert_eq!(
        discovery_dashboard(database.clone(), None)
            .await
            .unwrap()
            .files,
        0
    );
    assert!(
        research::discovery_profile(database, candidate.file_id.clone())
            .await
            .is_err()
    );
    assert_eq!(std::fs::read(source).unwrap(), before);
}
#[tokio::test]
async fn malformed_sqlite_is_not_reported_as_inspected() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("bad");
    std::fs::write(&path, b"SQLite format 3\0truncated").unwrap();
    assert!(sqlite::inspect(&path).await.is_err());
}

#[tokio::test]
async fn declarative_raw_extraction_requires_validation_and_explicit_approval() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.sqlite");
    let dbpath = root.path().join("case.sqlite");
    std::fs::File::create(&dbpath).unwrap();
    let database = dbpath.to_str().unwrap().to_string();
    let source = path.to_str().unwrap();
    let mut input = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    sqlx::raw_sql("CREATE TABLE events(id INTEGER PRIMARY KEY,device TEXT,number REAL,raw BLOB,missing TEXT); INSERT INTO events VALUES(1,'phone',1.25,X'0102',NULL);").execute(&mut input).await.unwrap();
    input.close().await.unwrap();
    let original = std::fs::read(&path).unwrap();
    let pool = crate::plugins::open_case_database(&database).await.unwrap();
    store::ensure(&pool).await.unwrap();
    sqlx::query("CREATE TABLE data_sources(id TEXT,case_id TEXT,path TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO data_sources VALUES('s','case',?)")
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO discovery_files(id,path,datasource,fingerprint,size,format,coverage,schema_json,observed_at,metadata_json) VALUES('file',?,'s','v1',?,'SQLite','Coverage unknown','[]','now','{}')").bind(source).bind(original.len() as i64).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO discovery_candidates(id,file_id,table_name,coverage,updated_at) VALUES('candidate','file','events','Coverage unknown','now')").execute(&pool).await.unwrap();
    let proposed =
        specification::discovery_propose_specification(database.clone(), "candidate".into())
            .await
            .unwrap();
    let id = proposed["id"].as_str().unwrap().to_string();
    assert!(specification::discovery_approve_specification(
        database.clone(),
        id.clone(),
        "Reviewed".into()
    )
    .await
    .is_err());
    let valid = specification::discovery_validate_specification(database.clone(), id.clone())
        .await
        .unwrap();
    assert_eq!(valid["validation"]["recordCount"], 1);
    assert_eq!(valid["preview"][0]["number"], 1.25);
    assert_eq!(valid["preview"][0]["missing"], serde_json::Value::Null);
    let artifact = specification::discovery_approve_specification(
        database.clone(),
        id.clone(),
        "Reviewed raw fields against source; no inferred semantics".into(),
    )
    .await
    .unwrap();
    let payload: String = sqlx::query_scalar("SELECT payload FROM plugin_results WHERE id=?")
        .bind(artifact)
        .fetch_one(&pool)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(
        payload["table"]["rows"][0]["sources"][0]["provenance"]["primaryKey"]["id"],
        1
    );
    assert!(
        specification::discovery_approve_specification(database.clone(), id, "again".into())
            .await
            .is_err()
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[tokio::test]
async fn wal_inspection_reads_live_schema_without_modifying_evidence() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("live.sqlite");
    let mut writer = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal),
    )
    .await
    .unwrap();
    sqlx::query("CREATE TABLE live_events(id INTEGER PRIMARY KEY,device TEXT)")
        .execute(&mut writer)
        .await
        .unwrap();
    sqlx::query("INSERT INTO live_events VALUES(1,'phone')")
        .execute(&mut writer)
        .await
        .unwrap();
    let wal = std::path::PathBuf::from(format!("{}-wal", path.display()));
    let db_before = std::fs::read(&path).unwrap();
    let wal_before = std::fs::read(&wal).unwrap();
    let schema = sqlite::inspect(&path).await.unwrap();
    assert!(schema.iter().any(|t| t.name == "live_events"));
    let records = research::sample(&path, "live_events", 20).await.unwrap();
    assert_eq!(records[0]["values"]["device"], "phone");
    assert_eq!(std::fs::read(&path).unwrap(), db_before);
    assert_eq!(std::fs::read(wal).unwrap(), wal_before);
    writer.close().await.unwrap();
}
#[tokio::test]
async fn controlled_comparison_counts_primary_key_changes() {
    let root = tempfile::tempdir().unwrap();
    let case = root.path().join("case.sqlite");
    std::fs::File::create(&case).unwrap();
    let database = case.to_str().unwrap().to_string();
    let pool = crate::plugins::open_case_database(&database).await.unwrap();
    store::ensure(&pool).await.unwrap();
    for (id, query) in [
        ("before", "INSERT INTO events VALUES(1,'one')"),
        ("after", "INSERT INTO events VALUES(1,'two'),(2,'added')"),
    ] {
        let path = root.path().join(format!("{id}.sqlite"));
        let mut input = sqlx::SqliteConnection::connect_with(
            &sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::query("CREATE TABLE events(id INTEGER PRIMARY KEY,value TEXT)")
            .execute(&mut input)
            .await
            .unwrap();
        sqlx::query(query).execute(&mut input).await.unwrap();
        input.close().await.unwrap();
        sqlx::query("INSERT INTO discovery_files(id,path,datasource,fingerprint,size,format,coverage,schema_json,observed_at,metadata_json) VALUES(?,?,'s','v1',?,'SQLite','Coverage unknown','[]','now','{}')").bind(id).bind(path.to_string_lossy().as_ref()).bind(std::fs::metadata(&path).unwrap().len() as i64).execute(&pool).await.unwrap();
    }
    let comparison = differential::discovery_compare(
        database,
        "before".into(),
        "after".into(),
        "Controlled record edit and insert".into(),
    )
    .await
    .unwrap();
    let records = &comparison["comparison"]["structures"][0]["recordComparison"];
    assert_eq!(records["inserted"], 1);
    assert_eq!(records["modified"], 1);
    assert_eq!(records["removed"], 0);
}
#[test]
#[ignore = "Explicit analyzer microbenchmark, not an end-to-end filesystem benchmark"]
fn benchmark_one_million_prefix_profiles() {
    let sample = br#"{"device":"00:11:22:33:44:55","event_time":"2026-01-01T12:00:00Z"}"#;
    let begin = std::time::Instant::now();
    let mut observations = 0;
    for _ in 0..1_000_000 {
        let profile = profile::analyze(std::hint::black_box(sample), sample.len() as u64);
        observations += profile.indicators.len();
    }
    assert_eq!(observations, 2_000_000);
    println!("PROFILE_MICROBENCH entries=1000000 sample_bytes={} elapsed_ms={} observations={} scope=synthetic-prefix-analyzer-only",sample.len(),begin.elapsed().as_millis(),observations);
}

#[tokio::test]
async fn direct_filesystem_exploration_reads_binary_and_saves_leads_without_a_scan() {
    let _serial = SCAN_TEST_GATE.lock().await;
    use std::sync::{atomic::AtomicBool, Arc};
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("case.sqlite");
    std::fs::File::create(&database).unwrap();
    let case = database.to_str().unwrap().to_string();
    let directory = folder.path().join("evidence_%");
    std::fs::create_dir(&directory).unwrap();
    let binary = directory.join("device_cache.bin");
    let text = directory.join("device_notes.log");
    let mut bytes = vec![0u8; 120000];
    let utf16 = "Bluetooth paired phone"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    bytes[128..128 + utf16.len()].copy_from_slice(&utf16);
    bytes[100000..100017].copy_from_slice(b"00:11:22:33:44:55");
    std::fs::write(&binary, &bytes).unwrap();
    std::fs::write(&text, b"Useful device configuration").unwrap();
    let sqlite = directory.join("events.sqlite");
    let mut source = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&sqlite)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    sqlx::query("CREATE TABLE events(id INTEGER PRIMARY KEY,note TEXT)")
        .execute(&mut source)
        .await
        .unwrap();
    sqlx::query("INSERT INTO events VALUES(1,'binary source clue')")
        .execute(&mut source)
        .await
        .unwrap();
    source.close().await.unwrap();
    let root = crate::indexing::engine_root(&database);
    std::fs::create_dir_all(&root).unwrap();
    let mut ledger = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("checkpoints.sqlite"))
            .create_if_missing(true),
    )
    .await
    .unwrap();
    sqlx::query("CREATE TABLE items(stage INTEGER,key TEXT,source TEXT,size INTEGER,fingerprint TEXT,data TEXT)").execute(&mut ledger).await.unwrap();
    for path in [&binary, &text, &sqlite] {
        sqlx::query("INSERT INTO items VALUES(0,?,?,?,'v1','{}')")
            .bind(path.to_str().unwrap())
            .bind(path.to_str().unwrap())
            .bind(std::fs::metadata(path).unwrap().len() as i64)
            .execute(&mut ledger)
            .await
            .unwrap();
    }
    let archive = directory.join("evidence.zip");
    {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        zip.start_file(
            "apps/com.test.android/payload.bin",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"Useful source string").unwrap();
        zip.finish().unwrap();
    }
    let archived = crate::zip_browser::inventory(&archive, 0).unwrap();
    let member = &archived[0];
    sqlx::query("INSERT INTO items VALUES(0,?,?,?,'v1',?)")
        .bind(&member.path)
        .bind(&member.path)
        .bind(member.size.unwrap() as i64)
        .bind(
            serde_json::json!({"archive":archive.to_string_lossy(),"member":member.display_path})
                .to_string(),
        )
        .execute(&mut ledger)
        .await
        .unwrap();
    ledger.close().await.unwrap();
    let pool = crate::plugins::open_case_database(&case).await.unwrap();
    sqlx::query("CREATE TABLE data_sources(id TEXT,path TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO data_sources VALUES('s',?)")
        .bind(directory.to_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let search = explore::search(&case, "device", directory.to_str().unwrap(), "", 1)
        .await
        .unwrap();
    assert_eq!(search["files"].as_array().unwrap().len(), 1);
    assert_eq!(search["hasMore"], true);
    let next = explore::search(
        &case,
        "device",
        directory.to_str().unwrap(),
        search["nextAfter"].as_str().unwrap(),
        1,
    )
    .await
    .unwrap();
    assert_eq!(next["files"].as_array().unwrap().len(), 1);
    assert_ne!(search["files"][0]["path"], next["files"][0]["path"]);
    assert_eq!(
        explore::database(&case, sqlite.to_str().unwrap(), None)
            .await
            .unwrap()["tables"][0]["name"],
        "events"
    );
    assert_eq!(
        explore::database(&case, sqlite.to_str().unwrap(), Some("events"))
            .await
            .unwrap()["records"][0]["values"]["note"],
        "binary source clue"
    );
    let stop = || Arc::new(AtomicBool::new(false));
    let zip_search = explore::search(
        &case,
        "com.test.android",
        &format!("{}!/apps/com.test.android", archive.display()),
        "",
        10,
    )
    .await
    .unwrap();
    assert_eq!(zip_search["files"].as_array().unwrap().len(), 1);
    assert_eq!(zip_search["files"][0]["path"], member.path);
    assert_eq!(
        explore::read(&case, &member.path, 0, 6, false, stop())
            .await
            .unwrap()["utf8"],
        "Useful"
    );

    let inspected = explore::inspect(&case, binary.to_str().unwrap(), 0, 1024, false, stop(), 4)
        .await
        .unwrap();
    assert!(inspected["strings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["encoding"] == "UTF-16LE"
            && s["text"] == "Bluetooth paired phone"
            && s["offset"] == 128));
    let late = explore::read(&case, binary.to_str().unwrap(), 100000, 17, false, stop())
        .await
        .unwrap();
    assert_eq!(late["utf8"], "00:11:22:33:44:55");
    assert_eq!(late["nextOffset"], 100017);
    assert_eq!(std::fs::read(&binary).unwrap(), bytes);
    assert!(
        explore::read(&case, database.to_str().unwrap(), 0, 100, false, stop())
            .await
            .is_err()
    );
    assert!(
        explore::read(&case, binary.to_str().unwrap(), 0, 65537, false, stop())
            .await
            .is_err()
    );
    let lead = explore::propose(
        &case,
        binary.to_str().unwrap(),
        "byte range 128-172",
        vec!["UTF-16LE string Bluetooth paired phone at byte 128".into()],
    )
    .await
    .unwrap();
    let candidate = lead["candidateId"].as_str().unwrap().to_string();
    assert_eq!(
        research::discovery_candidate(case.clone(), candidate.clone())
            .await
            .unwrap()["sourcePath"],
        binary.to_str().unwrap()
    );
    discovery_scan(case.clone()).await.unwrap();
    assert!(
        research::candidate(&pool, &candidate).await.is_ok(),
        "A later SQLite-oriented scan must preserve a manually proposed binary lead"
    );
}
