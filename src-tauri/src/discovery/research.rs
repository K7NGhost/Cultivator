use super::{profile, sqlite, store};
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use std::path::Path;
pub async fn file(pool: &SqlitePool, file_id: &str) -> Result<sqlx::sqlite::SqliteRow, String> {
    sqlx::query("SELECT * FROM discovery_files WHERE id=? AND present=1")
        .bind(file_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("File is not in this case's current discovery inventory".into())
}
pub async fn candidate(
    pool: &SqlitePool,
    candidate_id: &str,
) -> Result<sqlx::sqlite::SqliteRow, String> {
    sqlx::query("SELECT c.*,f.path,f.fingerprint,f.size,f.datasource FROM discovery_candidates c JOIN discovery_files f ON f.id=c.file_id WHERE c.id=? AND c.active=1 AND f.present=1").bind(candidate_id).fetch_optional(pool).await.map_err(|e|e.to_string())?.ok_or("Candidate is not active in this case".into())
}
pub async fn audit(pool: &SqlitePool, action: &str, subject: &str) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO discovery_events(session,action,subject,created_at) VALUES('research',?,?,?)",
    )
    .bind(action)
    .bind(subject)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}
#[tauri::command]
pub async fn discovery_files(
    case_database_path: String,
    query: Option<String>,
    errors_only: Option<bool>,
    offset: Option<i64>,
) -> Result<Value, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let query = query.unwrap_or_default();
    if query.len() > 256 {
        return Err("Filter exceeds 256 bytes".into());
    }
    let rows=sqlx::query("SELECT id,path,datasource,size,format,coverage,error,present,observed_at FROM discovery_files WHERE present=1 AND (?=0 OR error IS NOT NULL) AND instr(lower(path||' '||format||' '||coverage),lower(?))>0 ORDER BY id LIMIT 100 OFFSET ?").bind(errors_only.unwrap_or(false)).bind(query).bind(offset.unwrap_or(0).clamp(0,1_000_000)).fetch_all(&pool).await.map_err(|e|e.to_string())?;
    Ok(json!(rows.into_iter().map(|r|json!({"id":r.get::<String,_>("id"),"path":r.get::<String,_>("path"),"datasource":r.get::<String,_>("datasource"),"size":r.get::<i64,_>("size"),"format":r.get::<String,_>("format"),"coverage":r.get::<String,_>("coverage"),"error":r.get::<Option<String>,_>("error"),"observedAt":r.get::<String,_>("observed_at")})).collect::<Vec<_>>()))
}
#[tauri::command]
pub async fn discovery_profile(
    case_database_path: String,
    file_id: String,
) -> Result<Value, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let row = file(&pool, &file_id).await?;
    let path: String = row.get("path");
    let size: i64 = row.get("size");
    let fingerprint: String = row.get("fingerprint");
    if let Some(cached) = row.get::<Option<String>, _>("profile_json") {
        return serde_json::from_str(&cached).map_err(|e| e.to_string());
    }
    let read_path = path.clone();
    let profile = tokio::task::spawn_blocking(move || {
        let bytes = crate::evidence::read_prefix(Path::new(&read_path), 65536)?;
        Ok::<_, String>(profile::analyze(&bytes, size.max(0) as u64))
    })
    .await
    .map_err(|e| e.to_string())??;
    let value = json!({"sourceFileId":file_id,"sourcePath":path,"fingerprint":fingerprint,"profile":profile});
    sqlx::query("UPDATE discovery_files SET profile_json=? WHERE id=? AND fingerprint=?")
        .bind(value.to_string())
        .bind(&file_id)
        .bind(fingerprint)
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;
    audit(&pool, "Profile file", &file_id).await?;
    Ok(value)
}
#[tauri::command]
pub async fn discovery_sample(
    case_database_path: String,
    candidate_id: String,
) -> Result<Value, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let row = candidate(&pool, &candidate_id).await?;
    let path: String = row.get("path");
    let table: String = row.get("table_name");
    if row.get::<i64, _>("size") > 64 * 1024 * 1024 {
        return Err("Database exceeds the 64 MiB sample limit".into());
    }
    let result = sample(Path::new(&path), &table, 20).await?;
    audit(&pool, "Sample source table", &candidate_id).await?;
    Ok(
        json!({"candidateId":candidate_id,"sourcePath":path,"table":table,"fingerprint":row.get::<String,_>("fingerprint"),"records":result,"limitations":["At most 20 records and 16 columns; cells truncated to 2048 characters. Sample ordinal is not a source record identifier.","Field meanings and timestamp epochs are unverified."]}),
    )
}
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
pub async fn sample(path: &Path, table: &str, limit: i64) -> Result<Vec<Value>, String> {
    use sqlx::Connection;
    let (_temporary, mut db) = sqlite::snapshot(path).await?;
    let definition:Option<String>=sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE type='table' AND name=? AND upper(sql) NOT LIKE '%VIRTUAL TABLE%'").bind(table).fetch_optional(&mut db).await.map_err(|e|e.to_string())?;
    if definition.is_none() {
        return Err("Sampling is restricted to ordinary source tables; views and virtual tables are not executed".into());
    }
    let columns = sqlx::query("SELECT name FROM pragma_table_info(?) LIMIT 16")
        .bind(table)
        .fetch_all(&mut db)
        .await
        .map_err(|e| e.to_string())?;
    if columns.is_empty() {
        return Ok(vec![]);
    }
    let projection=columns.iter().map(|r|{let column=quoted(r.get("name"));format!("CASE WHEN typeof({column})='blob' THEN '[binary]' ELSE substr(CAST({column} AS TEXT),1,2048) END")}).collect::<Vec<_>>().join(",");
    let rows = sqlx::query(&format!(
        "SELECT {projection} FROM {} LIMIT ?",
        quoted(table)
    ))
    .bind(limit.clamp(1, 100))
    .fetch_all(&mut db)
    .await
    .map_err(|e| e.to_string())?;
    let mut records = vec![];
    let mut used = 0;
    for (ordinal, row) in rows.iter().enumerate() {
        let mut values = serde_json::Map::new();
        for (i, column) in columns.iter().enumerate() {
            values.insert(
                column.get::<String, _>("name"),
                json!(row.get::<Option<String>, _>(i)),
            );
        }
        let record = json!({"sampleOrdinal":ordinal,"values":values});
        used += record.to_string().len();
        if used > 131072 {
            break;
        }
        records.push(record);
    }
    db.close().await.map_err(|e| e.to_string())?;
    Ok(records)
}
#[tauri::command]
pub async fn discovery_bytes(
    case_database_path: String,
    file_id: String,
    offset: u64,
    length: usize,
) -> Result<Value, String> {
    if length == 0 || length > 4096 || offset > 262144 {
        return Err("Read at most 4096 bytes within the first 256 KiB".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let row = file(&pool, &file_id).await?;
    let path: String = row.get("path");
    let source = path.clone();
    let bytes = tokio::task::spawn_blocking(move || {
        crate::evidence::read_prefix(Path::new(&source), offset as usize + length)
    })
    .await
    .map_err(|e| e.to_string())??;
    let bytes = bytes.get(offset as usize..).unwrap_or(&[]);
    audit(&pool, "Read bounded bytes", &file_id).await?;
    Ok(
        json!({"sourceFileId":file_id,"sourcePath":path,"offset":offset,"length":bytes.len(),"hex":bytes.iter().map(|b|format!("{b:02x}")).collect::<String>()}),
    )
}
#[tauri::command]
pub async fn discovery_candidate(
    case_database_path: String,
    candidate_id: String,
) -> Result<Value, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let row = candidate(&pool, &candidate_id).await?;
    let hypotheses = sqlx::query(
        "SELECT * FROM discovery_hypotheses WHERE candidate_id=? ORDER BY created_at DESC LIMIT 20",
    )
    .bind(&candidate_id)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(
        json!({"candidateId":candidate_id,"fileId":row.get::<String,_>("file_id"),"sourcePath":row.get::<String,_>("path"),"kind":row.get::<String,_>("kind"),"structureLocator":row.get::<String,_>("table_name"),"table":if row.get::<String,_>("kind")=="SQLite table"{Some(row.get::<String,_>("table_name"))}else{None},"coverage":row.get::<String,_>("coverage"),"priority":row.get::<i64,_>("priority"),"observations":serde_json::from_str::<Value>(row.get("observations")).unwrap_or(json!([])),"status":row.get::<String,_>("status"),"hypotheses":hypotheses.iter().map(|h|json!({"id":h.get::<String,_>("id"),"interpretation":h.get::<String,_>("interpretation"),"support":serde_json::from_str::<Value>(h.get("support")).unwrap_or(json!([])),"contradictions":serde_json::from_str::<Value>(h.get("contradictions")).unwrap_or(json!([])),"alternatives":serde_json::from_str::<Value>(h.get("alternatives")).unwrap_or(json!([])),"requirements":serde_json::from_str::<Value>(h.get("requirements")).unwrap_or(json!([])),"status":h.get::<String,_>("status")})).collect::<Vec<_>>()}),
    )
}
#[tauri::command]
pub async fn discovery_hypothesis(
    case_database_path: String,
    candidate_id: String,
    interpretation: String,
    support: Vec<String>,
    contradictions: Vec<String>,
    alternatives: Vec<String>,
    requirements: Vec<String>,
) -> Result<String, String> {
    if interpretation.trim().is_empty()
        || interpretation.len() > 4096
        || [&support, &contradictions, &alternatives, &requirements]
            .iter()
            .any(|v| v.len() > 20 || v.iter().any(|s| s.len() > 2048))
    {
        return Err("Hypothesis exceeds bounded text limits".into());
    }
    if alternatives.is_empty() || requirements.is_empty() {
        return Err("Include alternative explanations and validation requirements".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    candidate(&pool, &candidate_id).await?;
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO discovery_hypotheses VALUES(?,?,?,?,?,?,?,'Unverified',?)")
        .bind(&id)
        .bind(&candidate_id)
        .bind(interpretation)
        .bind(json!(support).to_string())
        .bind(json!(contradictions).to_string())
        .bind(json!(alternatives).to_string())
        .bind(json!(requirements).to_string())
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;
    audit(&pool, "Create unverified hypothesis", &id).await?;
    Ok(id)
}
