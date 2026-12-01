use super::*;
use serde_json::json;
use sqlx::SqlitePool;

async fn fixture() -> (tempfile::TempDir, String, SqlitePool) {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("case.sqlite");
    fs::write(&database, []).unwrap();
    let database = database.to_string_lossy().into_owned();
    let pool = crate::plugins::open_case_database(&database).await.unwrap();
    sqlx::raw_sql("CREATE TABLE cases(id TEXT,name TEXT,examiner TEXT,reference TEXT,description TEXT,created_at TEXT); INSERT INTO cases VALUES('case','Case <script>alert(1)</script>','Examiner','REF-1','Saved case description','2026-01-01'); CREATE TABLE data_sources(id TEXT PRIMARY KEY,case_id TEXT,name TEXT,type TEXT,path TEXT,created_at TEXT); INSERT INTO data_sources VALUES('phone','case','Phone','logicalFiles','/evidence/phone.zip','2026-01-01'),('other','case','Excluded source','logicalFiles','/evidence/excluded','2026-01-01');").execute(&pool).await.unwrap();
    crate::plugins::ensure_plugin_tables(&pool).await.unwrap();
    sqlx::raw_sql("INSERT INTO plugin_jobs(id,case_id,plugin_id,datasource_id,status,started_at) VALUES('old','case','parser','phone','complete','2025-01-01'),('latest','case','parser','phone','complete','2026-01-01'),('other','case','parser','other','complete','2026-01-01');").execute(&pool).await.unwrap();
    let records = (0..520)
        .map(|n| json!({"message":format!("Included row {n}"),"timestamp":"2026-01-01T12:00:00Z"}))
        .collect::<Vec<_>>();
    for (id, job, source, payload) in [
        (
            "artifact",
            "latest",
            "phone",
            json!({"kind":"custom_table","table":{"columns":[{"key":"message","label":"Message"},{"key":"timestamp","label":"Timestamp","format":"datetime"}],"rows":records}}),
        ),
        (
            "stale",
            "old",
            "phone",
            json!({"kind":"note","text":"STALE_RECORD_MUST_NOT_APPEAR"}),
        ),
        (
            "private",
            "other",
            "other",
            json!({"kind":"note","text":"OTHER_DATASOURCE_RECORD"}),
        ),
    ] {
        sqlx::query("INSERT INTO plugin_results(id,job_id,plugin_id,datasource_id,file_path,result_kind,label,payload,created_at) VALUES(?,?,'parser',?,'/evidence/messages.db','custom_table','Messages',?,'2026-01-01')").bind(id).bind(job).bind(source).bind(payload.to_string()).execute(&pool).await.unwrap();
    }
    sqlx::raw_sql(TAG_SCHEMA).execute(&pool).await.unwrap();
    for (index, record) in records.iter().enumerate() {
        tag(&pool, "artifact", index as i64, record, "Evidence").await;
    }
    tag(&pool, "artifact", 0, &records[0], "Follow up").await;
    tag(
        &pool,
        "stale",
        0,
        &json!({"kind":"note","text":"STALE_RECORD_MUST_NOT_APPEAR"}),
        "Evidence",
    )
    .await;
    tag(
        &pool,
        "private",
        0,
        &json!({"kind":"note","text":"OTHER_DATASOURCE_RECORD"}),
        "Evidence",
    )
    .await;
    let photo = directory.path().join("photo.png");
    fs::write(&photo, b"saved image bytes").unwrap();
    let photo = photo.to_string_lossy().into_owned();
    let unselected = directory.path().join("unselected.png");
    fs::write(&unselected, b"other image").unwrap();
    let unselected = unselected.to_string_lossy().into_owned();
    for (id, path, name) in [
        ("photo", &photo, "photo.png"),
        ("unselected", &unselected, "unselected.png"),
    ] {
        sqlx::query("INSERT INTO media_gallery_items(id,job_id,datasource_id,media_type,path,name,payload,updated_at) VALUES(?,'latest','phone','image',?,?,?,'2026-01-01')").bind(id).bind(path).bind(name).bind(json!({"format":"PNG","size":17,"width":10,"height":20,"metadata":[{"label":"SHA-256","value":"stored-image-hash"}]}).to_string()).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO media_classifications(path,category,updated_at) VALUES(?,0,'2026-01-01'),(?,1,'2026-01-01')").bind(&photo).bind(&unselected).execute(&pool).await.unwrap();
    (directory, database, pool)
}

const TAG_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS artifact_row_tags (
    artifact_id TEXT NOT NULL REFERENCES plugin_results(id) ON DELETE CASCADE,
    entry_index INTEGER NOT NULL, fingerprint TEXT NOT NULL,
    tag_name TEXT NOT NULL COLLATE NOCASE, created_at TEXT NOT NULL,
    PRIMARY KEY(artifact_id,entry_index,fingerprint,tag_name));";

async fn tag(pool: &SqlitePool, artifact: &str, entry: i64, value: &serde_json::Value, name: &str) {
    sqlx::query("INSERT INTO artifact_row_tags VALUES(?,?,?,?,'2026-01-01')")
        .bind(artifact)
        .bind(entry)
        .bind(crate::artifact_view::tags::fingerprint(value))
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
}

fn request() -> ReportRequest {
    ReportRequest {
        map_selection_ids: vec![],
        include_map: false,
        include_satellite: false,
        satellite_maps: vec![],
        interactive_maps: vec![],
        title: "Examination report".into(),
        examiner: "Report examiner".into(),
        notes: "Reviewed findings & notes".into(),
        datasource_ids: vec![],
        sections: vec![
            ReportSection::CaseInformation,
            ReportSection::Artifacts,
            ReportSection::Media,
        ],
        media_categories: vec![0],
        artifact_tags: vec!["evidence".into()],
    }
}

#[tokio::test]
async fn saved_map_and_drone_points_are_scoped_tables_with_optional_offline_maps() {
    let (_directory, database, pool) = fixture().await;
    sqlx::query("CREATE TABLE map_point_selections(id TEXT PRIMARY KEY,name TEXT,kind TEXT,created_at TEXT,payload TEXT)").execute(&pool).await.unwrap();
    for (id, kind, longitude) in [
        ("map-selection", "map", 10.0),
        ("drone-selection", "drone", 11.0),
    ] {
        let payload = json!({"timeZone":"UTC","dates":{"from":"2026-01-01","to":"2026-01-02","includeUndated":false},"layers":[{"id":"original-layer","label":"Saved source","filePath":"/evidence/track.gpx","datasourceId":"phone","collection":{"features":[{"geometry":{"type":"Point","coordinates":[longitude,20.0]},"properties":{"timestamp":"2026-01-01T12:00:00Z","sourceFeature":3,"sourceVertex":9,"note":"<script>HOSTILE_POINT</script>"}}]}}]});
        sqlx::query("INSERT INTO map_point_selections VALUES(?,?,?,'2026-01-01',?)")
            .bind(id)
            .bind(format!("Selection {id}"))
            .bind(kind)
            .bind(payload.to_string())
            .execute(&pool)
            .await
            .unwrap();
    }
    let catalog = case_report_catalog(database.clone()).await.unwrap();
    assert_eq!(catalog.map_selections.len(), 2);
    assert_eq!(catalog.map_selections[0].points, 1);
    let mut options = request();
    options.sections = vec![ReportSection::MapPoints, ReportSection::DronePoints];
    options.map_selection_ids = vec!["map-selection".into()];
    let report = generate_case_report(database.clone(), options.clone())
        .await
        .unwrap();
    let text = fs::read_to_string(&report.path).unwrap();
    assert!(text.contains("10.0000000"));
    assert!(!text.contains("Selection drone-selection"));
    assert!(!text.contains("<svg"));
    assert!(text.contains("&lt;script&gt;HOSTILE_POINT&lt;/script&gt;"));
    assert!(text.contains("Source vertex: 9"));
    options.map_selection_ids.push("drone-selection".into());
    options.include_map = true;
    let report = generate_case_report(database.clone(), options.clone())
        .await
        .unwrap();
    let text = fs::read_to_string(&report.path).unwrap();
    assert_eq!(text.matches("<svg").count(), 2);
    assert!(text.contains("Selection drone-selection"));
    assert_eq!(report.counts.iter().map(|item| item.rows).sum::<u64>(), 2);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1024, 672)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    options.include_satellite = true;
    for id in ["map-selection", "drone-selection"] {
        use sha2::{Digest, Sha256};
        let raw: String = sqlx::query_scalar("SELECT payload FROM map_point_selections WHERE id=?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        options.satellite_maps.push(types::SatelliteMapImage {
            selection_id: id.into(),
            layer_id: "original-layer".into(),
            snapshot_sha256: format!("{:x}", Sha256::digest(raw.as_bytes())),
            captured_at: "2026-01-02T00:00:00Z".into(),
            png: png.get_ref().clone(),
            bounds: Some(if id == "map-selection" {
                [9.9, 19.9, 10.1, 20.1]
            } else {
                [10.9, 19.9, 11.1, 20.1]
            }),
        });
    }
    let satellite = generate_case_report(database.clone(), options.clone())
        .await
        .unwrap();
    let html = fs::read_to_string(&satellite.path).unwrap();
    assert!(satellite.include_satellite);
    assert!(html.contains("data-map-in"));
    assert!(html.contains("data-target=\"mapPoints-1-point-1\""));
    assert!(html.contains("<tr id=\"mapPoints-1-point-1\""));
    assert!(html.contains("cx=\"512.000\""));
    assert!(html.contains("script-src 'nonce-"));
    if let Ok(root) = std::env::var("CULTIVATOR_REPORT_REVIEW_DIR") {
        let root = std::path::PathBuf::from(root);
        fs::create_dir_all(root.join("maps")).unwrap();
        fs::write(root.join("coordinate-report.html"), &text).unwrap();
        fs::write(root.join("satellite-report.html"), &html).unwrap();
        for entry in fs::read_dir(
            std::path::Path::new(&satellite.path)
                .parent()
                .unwrap()
                .join("maps"),
        )
        .unwrap()
        {
            let entry = entry.unwrap();
            fs::copy(entry.path(), root.join("maps").join(entry.file_name())).unwrap();
        }
    }
    assert_eq!(html.matches("<img src=\"maps/").count(), 2);
    assert!(!html.contains("https://services.arcgisonline.com"));
    let image_path = std::path::Path::new(&satellite.path)
        .parent()
        .unwrap()
        .join("maps");
    assert_eq!(fs::read_dir(image_path).unwrap().count(), 1);
    options.satellite_maps[0].snapshot_sha256 = "changed".into();
    assert!(generate_case_report(database.clone(), options.clone())
        .await
        .err()
        .unwrap()
        .contains("changed"));
    options.satellite_maps.clear();
    assert!(generate_case_report(database.clone(), options.clone())
        .await
        .err()
        .unwrap()
        .contains("missing"));
    for (id, section) in [
        ("map-selection", ReportSection::MapPoints),
        ("drone-selection", ReportSection::DronePoints),
    ] {
        use sha2::{Digest, Sha256};
        let raw: String = sqlx::query_scalar("SELECT payload FROM map_point_selections WHERE id=?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        options.interactive_maps.push(types::InteractiveReportMap {
            section,
            selection_digests: vec![types::MapSelectionDigest {
                id: id.into(),
                sha256: format!("{:x}", Sha256::digest(raw.as_bytes())),
            }],
            html: "<!doctype html><html><body>MapLibre viewer fixture</body></html>".into(),
        });
    }
    let interactive = generate_case_report(database.clone(), options.clone())
        .await
        .unwrap();
    assert_eq!(interactive.map_viewer.as_deref(), Some("maplibre"));
    let html = fs::read_to_string(&interactive.path).unwrap();
    assert_eq!(html.matches("<iframe").count(), 2);
    assert!(html.contains("sandbox=\"allow-scripts\""));
    assert!(!html.contains("<svg"));
    assert_eq!(
        interactive
            .counts
            .iter()
            .map(|count| count.rows)
            .sum::<u64>(),
        2
    );
    if let Ok(root) = std::env::var("CULTIVATOR_REPORT_REVIEW_DIR") {
        fs::write(
            std::path::Path::new(&root).join("maplibre-report.html"),
            html,
        )
        .unwrap();
    }
    options.interactive_maps[0].selection_digests[0].sha256 = "stale".into();
    assert!(generate_case_report(database.clone(), options)
        .await
        .err()
        .unwrap()
        .contains("changed"));
    sqlx::query("DELETE FROM map_point_selections")
        .execute(&pool)
        .await
        .unwrap();
    assert!(fs::read_to_string(&report.path)
        .unwrap()
        .contains("Selection drone-selection"));
    pool.close().await;
}

#[tokio::test]
async fn generates_complete_scoped_offline_html_and_persists_report_history() {
    let (directory, database, _pool) = fixture().await;
    let report = generate_case_report(database.clone(), request())
        .await
        .unwrap();
    let html = fs::read_to_string(&report.path).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("<h3>Messages</h3>"));
    assert!(html.contains("<th scope=\"col\">Message</th>"));
    assert!(html.contains("<th scope=\"col\">Timestamp</th>"));
    assert!(html.contains("520 entries"));
    assert!(!html.contains("&quot;message&quot;:"));
    assert!(
        html.contains("Included row 519"),
        "reports must include rows beyond UI pagination"
    );
    assert!(
        html.contains("OTHER_DATASOURCE_RECORD"),
        "reports cover every datasource"
    );
    assert!(html.contains("Excluded source"));
    assert!(!html.contains("STALE_RECORD_MUST_NOT_APPEAR"));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<img src=x"));
    assert!(html.contains("stored-image-hash"));
    assert!(html.contains("0 · Non-pertinent"));
    assert!(html.contains("<th scope=\"col\">Tags</th>"));
    assert!(html.contains("Evidence\nFollow up"));
    assert!(
        !html.contains("unselected.png"),
        "unselected classifications must not be exported"
    );
    assert!(html.contains("src=\"media/0001-photo.png\""));
    assert!(html.contains("href=\"media/0001-photo.png\""));
    let exported = std::path::Path::new(&report.path)
        .parent()
        .unwrap()
        .join("media/0001-photo.png");
    assert_eq!(fs::read(exported).unwrap(), b"saved image bytes");
    assert_eq!(report.media_files, 1);
    assert_eq!(report.artifact_tags, vec!["evidence".to_string()]);
    let catalog = case_report_catalog(database.clone()).await.unwrap();
    let evidence = catalog
        .artifact_tags
        .iter()
        .find(|tag| tag.name == "Evidence")
        .unwrap();
    // Counts span all datasources (520 + the other source's row), never stale runs.
    assert_eq!(evidence.count, 521);
    let classified: Vec<_> = catalog
        .media_classifications
        .iter()
        .filter(|option| option.count > 0)
        .map(|option| option.value)
        .collect();
    assert_eq!(classified, vec![0, 1]);
    assert!(html.contains("Reviewed findings &amp; notes"));
    assert!(html.contains("href=\"#artifacts\""));
    assert!(html.contains("@media print"));
    assert!(!html.contains("https://"));
    assert_eq!(
        report
            .counts
            .iter()
            .find(|count| count.section == ReportSection::Artifacts)
            .unwrap()
            .rows,
        521
    );
    assert_eq!(report.datasource_ids.len(), 2);
    let (size, hash) = storage::digest(std::path::Path::new(&report.path)).unwrap();
    assert_eq!(size, report.size_bytes);
    assert_eq!(hash, report.sha256);
    let library = list_case_reports(database.clone()).await.unwrap();
    assert_eq!(library.reports.len(), 1);
    assert!(library.warnings.is_empty());
    assert_eq!(library.reports[0].id, report.id);
    assert!(storage::resolve(&database, "../case.sqlite").is_err());
    assert!(fs::read_dir(directory.path().join("reports"))
        .unwrap()
        .all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".pending")));
}

#[tokio::test]
async fn respects_section_choices_and_handles_empty_cases_without_plugin_tables() {
    let (_directory, database, pool) = fixture().await;
    let mut options = request();
    options.sections = vec![ReportSection::CaseInformation];
    options.datasource_ids.clear();
    let report = generate_case_report(database.clone(), options.clone())
        .await
        .unwrap();
    let html = fs::read_to_string(&report.path).unwrap();
    assert!(!html.contains("id=\"artifacts\""));
    assert!(!html.contains("stored-image-hash"));
    sqlx::raw_sql("DROP TABLE plugin_logs; DROP TABLE media_gallery_items; DROP TABLE plugin_results; DROP TABLE plugin_jobs;").execute(&pool).await.unwrap();
    let catalog = case_report_catalog(database.clone()).await.unwrap();
    assert_eq!(
        catalog
            .sections
            .iter()
            .find(|count| count.section == ReportSection::Artifacts)
            .unwrap()
            .rows,
        0
    );
    options.datasource_ids = vec!["phone".into()];
    options.sections = vec![ReportSection::Media];
    let report = generate_case_report(database, options).await.unwrap();
    // Classified media is reported even when it can no longer be linked to a datasource.
    assert!(fs::read_to_string(&report.path)
        .unwrap()
        .contains("Not linked to a datasource"));
    assert_eq!(report.media_files, 1);
}

#[tokio::test]
async fn validation_and_generation_failures_never_publish_partial_reports() {
    let (directory, database, pool) = fixture().await;
    let mut invalid = request();
    invalid.title = " ".into();
    assert!(generate_case_report(database.clone(), invalid)
        .await
        .is_err());
    let mut invalid = request();
    invalid.sections.clear();
    assert!(generate_case_report(database.clone(), invalid)
        .await
        .is_err());
    let mut invalid = request();
    invalid.media_categories.clear();
    assert!(generate_case_report(database.clone(), invalid)
        .await
        .is_err());
    let mut invalid = request();
    invalid.artifact_tags = vec!["  ".into()];
    assert!(generate_case_report(database.clone(), invalid)
        .await
        .is_err());
    for retired in [
        ReportSection::EvidenceSources,
        ReportSection::Timeline,
        ReportSection::ProcessingLog,
    ] {
        let mut invalid = request();
        invalid.sections = vec![retired];
        assert!(generate_case_report(database.clone(), invalid)
            .await
            .is_err());
    }
    sqlx::query("UPDATE plugin_results SET payload='invalid JSON' WHERE id='artifact'")
        .execute(&pool)
        .await
        .unwrap();
    let mut invalid = request();
    invalid.sections = vec![ReportSection::Artifacts];
    assert!(generate_case_report(database.clone(), invalid)
        .await
        .is_err());
    assert!(list_case_reports(database)
        .await
        .unwrap()
        .reports
        .is_empty());
    assert_eq!(
        fs::read_dir(directory.path().join("reports"))
            .unwrap()
            .count(),
        0
    );
}

#[tokio::test]
async fn presents_artifact_groups_with_labelled_columns_and_readable_nested_values() {
    let (_directory, database, pool) = fixture().await;
    sqlx::query("DELETE FROM plugin_results")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM artifact_row_tags")
        .execute(&pool)
        .await
        .unwrap();
    let records = [
        (
            "contacts-a",
            "contact",
            json!({"kind":"contact","label":"Alice", "name":"Alice <script>unsafe()</script>","phones":["123","456"],"details":{"verified":false,"count":0}}),
        ),
        (
            "contacts-b",
            "contact",
            json!({"kind":"contact","label":"Bob", "name":"Bob","email":"bob@example.test"}),
        ),
        (
            "table-a",
            "custom_table",
            json!({"kind":"custom_table","table":{"name":"Application activity","columns":[{"key":"app","label":"Application name"},{"key":"recordedAt","label":"Recorded at"}],"rows":[{"app":"Mail","recordedAt":0,"extraField":"saved extra value","items":["one","two"]}]},"parser":{"artifact":{"object_columns":[{"name":"recordedAt","type":"datetime"}]}}}),
        ),
        (
            "table-b",
            "custom_table",
            json!({"kind":"custom_table","table":{"name":"Application activity","columns":[{"key":"app","label":"Application name"}],"rows":[{"app":"Maps","laterColumn":"later value"}]}}),
        ),
        (
            "empty",
            "custom_table",
            json!({"kind":"custom_table","table":{"name":"Empty artifact","columns":[{"key":"name","label":"Name"}],"rows":[]}}),
        ),
        (
            "inferred",
            "custom_table",
            json!({"kind":"custom_table","table":{"name":"Inferred columns","rows":[{"eventName":"Opened","success":true},{"eventName":"Closed","exitCode":0}]}}),
        ),
        (
            "untagged",
            "custom_table",
            json!({"kind":"custom_table","table":{"name":"Untagged","rows":[{"text":"UNTAGGED_MUST_NOT_APPEAR"}]}}),
        ),
        (
            "partly",
            "custom_table",
            json!({"kind":"custom_table","table":{"name":"Partly tagged","rows":[{"text":"tagged row"},{"text":"UNTAGGED_SIBLING_MUST_NOT_APPEAR"},{"text":"STALE_TAG_MUST_NOT_APPEAR"}]}}),
        ),
    ];
    for (id, kind, payload) in &records {
        sqlx::query("INSERT INTO plugin_results(id,job_id,plugin_id,datasource_id,file_path,result_kind,label,payload,created_at) VALUES(?,'latest','parser','phone','/evidence/apps.db',?,'Saved artifact',?,'2026-01-01')")
            .bind(id).bind(kind).bind(payload.to_string()).execute(&pool).await.unwrap();
    }
    for (id, _, payload) in &records {
        match payload["table"]["rows"].as_array() {
            Some(rows) if *id != "untagged" && *id != "partly" => {
                for (index, row) in rows.iter().enumerate() {
                    tag(&pool, id, index as i64, row, "Evidence").await;
                }
            }
            None => tag(&pool, id, 0, payload, "Evidence").await,
            _ => {}
        }
    }
    tag(
        &pool,
        "partly",
        0,
        &json!({"text":"tagged row"}),
        "Evidence",
    )
    .await;
    // The tag was made on a different value at this index, e.g. before a parser re-run.
    tag(&pool, "partly", 2, &json!({"text":"replaced"}), "Evidence").await;
    tag(
        &pool,
        "untagged",
        0,
        &json!({"text":"UNTAGGED_MUST_NOT_APPEAR"}),
        "Other tag",
    )
    .await;
    let mut options = request();
    options.sections = vec![ReportSection::Artifacts];
    let record = generate_case_report(database, options).await.unwrap();
    let html = fs::read_to_string(&record.path).unwrap();
    assert_eq!(record.counts[0].rows, 7);
    assert!(html.contains("tagged row"));
    assert!(!html.contains("UNTAGGED_MUST_NOT_APPEAR"));
    assert!(!html.contains("UNTAGGED_SIBLING_MUST_NOT_APPEAR"));
    assert!(!html.contains("STALE_TAG_MUST_NOT_APPEAR"));
    assert!(!html.contains("<h3>Empty artifact</h3>"));
    assert_eq!(html.matches("<h3>Application activity</h3>").count(), 1);
    assert_eq!(html.matches("<h3>Contact</h3>").count(), 1);
    for label in [
        "Application name",
        "Recorded at",
        "Extra field",
        "Later column",
        "Event name",
        "Exit code",
        "Phones",
    ] {
        assert!(
            html.contains(&format!("<th scope=\"col\">{label}</th>")),
            "Missing column: {label}"
        );
    }
    assert!(html.contains("1970-01-01 00:00:00.000 UTC\nRecorded: 0"));
    assert!(html.contains("Verified: No"));
    assert!(html.contains("Count: 0"));
    assert!(html.contains("one\ntwo"));
    assert!(html.contains("123\n456"));
    assert!(html.contains("later value"));
    assert!(html.contains("bob@example.test"));
    assert!(html.contains("Alice &lt;script&gt;unsafe()&lt;/script&gt;"));
    assert!(!html.contains("<script>unsafe()"));
    assert!(!html.contains("&quot;app&quot;:"));
    assert!(!html.contains("object_columns"));
    assert!(html.contains("/evidence/apps.db"));
    assert!(html.contains("aria-label=\"Artifact tables\""));
    assert!(html.contains("href=\"#artifact-1\""));
}
