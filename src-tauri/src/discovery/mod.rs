pub(crate) mod binary;
pub(crate) mod differential;
pub(crate) mod explore;
mod profile;
mod reconcile;
pub(crate) mod research;
pub(crate) mod specification;
pub(crate) mod sqlite;
mod store;
#[cfg(test)]
mod tests;
use serde::Serialize;
use sqlx::{Connection, Row, SqlitePool};
use std::path::Path;
static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
fn id(value: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(value.as_bytes()))
}
fn normalized(value: &str) -> String {
    value
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .trim_end_matches('/')
        .to_string()
}
fn contains(root: &str, path: &str) -> bool {
    let mut r = normalized(root);
    let mut p = normalized(path);
    if r.as_bytes().get(1) == Some(&b':') {
        r = r.to_lowercase();
        p = p.to_lowercase();
    }
    p == r || p.starts_with(&format!("{r}/"))
}
async fn exists(pool: &SqlitePool, name: &str) -> Result<bool, String> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name=?)")
        .bind(name)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub processed: usize,
    pub done: bool,
    pub session: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub path: String,
    pub datasource: String,
    pub table_name: String,
    pub kind: String,
    pub file_id: String,
    pub priority: i64,
    pub observations: Vec<String>,
    pub coverage: String,
    pub status: String,
    pub columns: Vec<sqlite::Column>,
    pub error: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub files: i64,
    pub databases: i64,
    pub inspected: i64,
    pub errors: i64,
    pub candidates: i64,
    pub reviewed: i64,
    pub rows: Vec<Candidate>,
}

async fn coverage(pool: &SqlitePool, path: &str) -> Result<(String, Vec<String>), String> {
    if !exists(pool, "plugin_results").await? || !exists(pool, "plugin_jobs").await? {
        return Ok(("Coverage unknown".into(), vec![]));
    }
    let rows=sqlx::query("SELECT CASE WHEN json_valid(r.payload) THEN json_extract(r.payload,'$.discoveryProvenance.tables') ELSE NULL END AS tables FROM plugin_results r JOIN plugin_jobs j ON r.job_id=j.id WHERE r.file_path=? AND j.status='complete' AND j.id IN (SELECT id FROM (SELECT id,ROW_NUMBER() OVER(PARTITION BY datasource_id,plugin_id ORDER BY started_at DESC,id DESC) AS n FROM plugin_jobs WHERE status='complete') WHERE n=1) LIMIT 128")
 .bind(path).fetch_all(pool).await.map_err(|e|e.to_string())?;
    let represented = !rows.is_empty();
    let mut tables = vec![];
    for row in rows {
        if let Some(value) = row.get::<Option<String>, _>("tables") {
            if let Ok(names) = serde_json::from_str::<Vec<String>>(&value) {
                tables.extend(names);
            }
        }
    }
    Ok((
        if represented {
            "Partially covered"
        } else {
            "Coverage unknown"
        }
        .into(),
        tables,
    ))
}

#[tauri::command]
pub async fn discovery_scan(case_database_path: String) -> Result<Batch, String> {
    let _guard = GATE
        .try_lock()
        .map_err(|_| "Discovery is already processing a page")?;
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    if exists(&pool, "plugin_results").await? {
        sqlx::query("CREATE INDEX IF NOT EXISTS discovery_artifact_source ON plugin_results(file_path,job_id)").execute(&pool).await.map_err(|e|e.to_string())?;
    }
    let ledger =
        crate::indexing::engine_root(Path::new(&case_database_path)).join("checkpoints.sqlite");
    if !ledger.is_file() {
        return Err("Run filesystem indexing first. Discovery reuses its inventory; it does not crawl evidence again.".into());
    }
    let mut index = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(ledger)
            .read_only(true),
    )
    .await
    .map_err(|e| e.to_string())?;
    let state = sqlx::query("SELECT cursor,session,done FROM discovery_state WHERE id=1")
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?;
    let (mut cursor, session) = match state {
        Some(row) if row.get::<i64, _>("done") == 0 => (
            row.get::<String, _>("cursor"),
            row.get::<String, _>("session"),
        ),
        _ => (String::new(), uuid::Uuid::new_v4().to_string()),
    };
    let roots=if exists(&pool,"data_source_paths").await?{sqlx::query("SELECT id AS datasource,path FROM data_sources UNION SELECT data_source_id AS datasource,path FROM data_source_paths").fetch_all(&pool).await}else{sqlx::query("SELECT id AS datasource,path FROM data_sources").fetch_all(&pool).await}.map_err(|e|e.to_string())?;
    let files=sqlx::query("SELECT key,source,size,fingerprint,data FROM items WHERE stage=0 AND key>? ORDER BY key LIMIT 32").bind(&cursor).fetch_all(&mut index).await.map_err(|e|e.to_string())?;
    for file in &files {
        let path: String = file.get("source");
        let file_id = id(&path);
        let fingerprint: String = file.get("fingerprint");
        let wal = std::fs::metadata(format!("{path}-wal"))
            .ok()
            .map(|m| format!("{}:{:?}", m.len(), m.modified()));
        let fingerprint = format!("{fingerprint}:{wal:?}");
        let size: i64 = file.get("size");
        let metadata: serde_json::Value =
            serde_json::from_str(file.get("data")).unwrap_or_default();
        let source_scope = metadata["archive"].as_str().unwrap_or(&path);
        let datasource = roots
            .iter()
            .filter(|r| contains(r.get::<&str, _>("path"), source_scope))
            .max_by_key(|r| r.get::<&str, _>("path").len())
            .map(|r| r.get::<String, _>("datasource"))
            .unwrap_or_else(|| "Unknown datasource".into());
        let (coverage, tables_covered) = coverage(&pool, &path).await?;
        let saved = sqlx::query(
            "SELECT fingerprint,format,schema_json,error FROM discovery_files WHERE id=?",
        )
        .bind(&file_id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?;
        let (format, schema, error) = if let Some(saved) = saved.filter(|s| {
            s.get::<&str, _>("fingerprint") == fingerprint
                && s.get::<Option<String>, _>("error").is_none()
        }) {
            (
                saved.get::<String, _>("format"),
                saved.get::<String, _>("schema_json"),
                None,
            )
        } else {
            match crate::evidence::read_prefix(Path::new(&path), 16) {
                Ok(header) if header == b"SQLite format 3\0" => {
                    if size > 64 * 1024 * 1024 {
                        (
                            "SQLite".into(),
                            "[]".into(),
                            Some("Database exceeds the 64 MiB inspection limit".into()),
                        )
                    } else {
                        match tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            sqlite::inspect(Path::new(&path)),
                        )
                        .await
                        {
                            Ok(Ok(tables)) => (
                                "SQLite".into(),
                                serde_json::to_string(&tables).map_err(|e| e.to_string())?,
                                None,
                            ),
                            result => (
                                "SQLite".into(),
                                "[]".into(),
                                Some(match result {
                                    Ok(Err(e)) => e,
                                    _ => "SQLite inspection timed out".into(),
                                }),
                            ),
                        }
                    }
                }
                Ok(_) => ("Other".into(), "[]".into(), None),
                Err(e) => ("Unknown".into(), "[]".into(), Some(e)),
            }
        };
        let now = chrono::Utc::now().to_rfc3339();
        let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
        sqlx::query("INSERT INTO discovery_files(id,path,datasource,fingerprint,size,format,coverage,schema_json,error,observed_at,metadata_json) VALUES(?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET present=1,datasource=excluded.datasource,fingerprint=excluded.fingerprint,size=excluded.size,format=excluded.format,coverage=excluded.coverage,schema_json=excluded.schema_json,error=excluded.error,observed_at=excluded.observed_at,metadata_json=excluded.metadata_json,profile_json=CASE WHEN discovery_files.fingerprint=excluded.fingerprint THEN discovery_files.profile_json ELSE NULL END")
   .bind(&file_id).bind(&path).bind(&datasource).bind(fingerprint).bind(size).bind(format).bind(&coverage).bind(&schema).bind(&error).bind(&now).bind(file.get::<String,_>("data")).execute(&mut *tx).await.map_err(|e|e.to_string())?;
        sqlx::query(
            "UPDATE discovery_candidates SET active=0 WHERE file_id=? AND kind='SQLite table'",
        )
        .bind(&file_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        for table in
            serde_json::from_str::<Vec<sqlite::Table>>(&schema).map_err(|e| e.to_string())?
        {
            let state = if tables_covered.contains(&table.name) {
                "Partially covered"
            } else {
                "Coverage unknown"
            };
            let (priority, observations) = profile::rank(
                &table.name,
                &table.columns,
                tables_covered.contains(&table.name),
            );
            sqlx::query("INSERT INTO discovery_candidates(id,file_id,table_name,coverage,updated_at,priority,observations) VALUES(?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET coverage=excluded.coverage,active=1,updated_at=excluded.updated_at,priority=excluded.priority,observations=excluded.observations,kind=excluded.kind")
    .bind(id(&format!("{file_id}:{}",table.name))).bind(&file_id).bind(&table.name).bind(state).bind(&now).bind(priority).bind(serde_json::to_string(&observations).map_err(|e|e.to_string())?).execute(&mut *tx).await.map_err(|e|e.to_string())?;
        }
        cursor = file.get("key");
        sqlx::query("INSERT OR REPLACE INTO discovery_state VALUES(1,?,?,0)")
            .bind(&cursor)
            .bind(&session)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
        tx.commit().await.map_err(|e| e.to_string())?;
        tokio::task::yield_now().await;
    }
    let done = files.len() < 32;
    if done {
        reconcile::removed(&case_database_path).await?;
    }
    sqlx::query("INSERT OR REPLACE INTO discovery_state VALUES(1,?,?,?)")
        .bind(cursor)
        .bind(&session)
        .bind(done)
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO discovery_events(session,action,subject,created_at) VALUES(?,?,?,?)")
        .bind(&session)
        .bind(if done {
            "Pass completed"
        } else {
            "Page checkpointed"
        })
        .bind(format!("{} inventory records", files.len()))
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Batch {
        processed: files.len(),
        done,
        session,
    })
}

#[tauri::command]
pub async fn discovery_dashboard(
    case_database_path: String,
    offset: Option<i64>,
) -> Result<Dashboard, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let counts=sqlx::query("SELECT COUNT(*) AS files,COALESCE(SUM(format='SQLite'),0) AS databases,COALESCE(SUM(format='SQLite' AND error IS NULL),0) AS inspected,COALESCE(SUM(error IS NOT NULL),0) AS errors FROM discovery_files WHERE present=1").fetch_one(&pool).await.map_err(|e|e.to_string())?;
    let candidates: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM discovery_candidates WHERE active=1")
            .fetch_one(&pool)
            .await
            .map_err(|e| e.to_string())?;
    let reviewed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM discovery_candidates WHERE active=1 AND status<>'Discovered'",
    )
    .fetch_one(&pool)
    .await
    .map_err(|e| e.to_string())?;
    let results=sqlx::query("SELECT c.*,f.path,f.datasource,f.schema_json,f.error FROM discovery_candidates c JOIN discovery_files f ON f.id=c.file_id WHERE c.active=1 ORDER BY c.priority DESC,c.id LIMIT 100 OFFSET ?").bind(offset.unwrap_or(0).max(0)).fetch_all(&pool).await.map_err(|e|e.to_string())?;
    let rows = results
        .into_iter()
        .map(|r| {
            let table_name: String = r.get("table_name");
            let columns = serde_json::from_str::<Vec<sqlite::Table>>(r.get("schema_json"))
                .unwrap_or_default()
                .into_iter()
                .find(|t| t.name == table_name)
                .map(|t| t.columns)
                .unwrap_or_default();
            Candidate {
                id: r.get("id"),
                file_id: r.get("file_id"),
                priority: r.get("priority"),
                observations: serde_json::from_str(r.get("observations")).unwrap_or_default(),
                path: r.get("path"),
                datasource: r.get("datasource"),
                table_name,
                kind: r.get("kind"),
                coverage: r.get("coverage"),
                status: r.get("status"),
                columns,
                error: r.get("error"),
            }
        })
        .collect();
    Ok(Dashboard {
        files: counts.get("files"),
        databases: counts.get("databases"),
        inspected: counts.get("inspected"),
        errors: counts.get("errors"),
        candidates,
        reviewed,
        rows,
    })
}
#[tauri::command]
pub async fn discovery_review(
    case_database_path: String,
    candidate_id: String,
    status: String,
) -> Result<(), String> {
    if !["Accepted", "Rejected", "Inconclusive"].contains(&status.as_str()) {
        return Err("Invalid review state".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let changed = sqlx::query("UPDATE discovery_candidates SET status=?,updated_at=? WHERE id=?")
        .bind(&status)
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(&candidate_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    if changed.rows_affected() != 1 {
        return Err("Candidate does not exist in this case".into());
    }
    sqlx::query(
        "INSERT INTO discovery_events(session,action,subject,created_at) VALUES('review',?,?,?)",
    )
    .bind(status)
    .bind(candidate_id)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}
