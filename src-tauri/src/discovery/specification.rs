//! Declarative identity extraction only. Never executes generated SQL/Python.
use super::{research, sqlite, store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Column, Connection, Row, TypeInfo, ValueRef};
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Specification {
    pub version: u32,
    pub candidate_id: String,
    pub source_file_id: String,
    pub table: String,
    pub columns: Vec<String>,
    pub source_hash: String,
    pub transformation: String,
    pub semantics: String,
}
async fn digest(path: &str) -> Result<String, String> {
    let path = path.to_string();
    tokio::task::spawn_blocking(move || {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let (local, wal) = sqlite::source_files(std::path::Path::new(&path))?;
        let mut hash = Sha256::new();
        for source in [local, wal] {
            if !source.exists() {
                continue;
            }
            let mut file = std::fs::File::open(&source).map_err(|e| e.to_string())?;
            let size = file.metadata().map_err(|e| e.to_string())?.len();
            if size > 64 * 1024 * 1024 {
                return Err("Source exceeds the 64 MiB validation limit".into());
            }
            hash.update(size.to_be_bytes());
            let mut buffer = [0u8; 65536];
            loop {
                let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
            }
        }
        Ok(format!("{:x}", hash.finalize()))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub(super) async fn extract(path: &str, spec: &Specification) -> Result<Vec<Value>, String> {
    if spec.version != 1
        || spec.transformation != "identity"
        || spec.columns.is_empty()
        || spec.columns.len() > 128
    {
        return Err("Unsupported extraction specification".into());
    }
    let (_temp, mut db) = sqlite::snapshot(std::path::Path::new(path)).await?;
    let regular:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=? AND upper(sql) NOT LIKE '%VIRTUAL TABLE%')").bind(&spec.table).fetch_one(&mut db).await.map_err(|e|e.to_string())?;
    if !regular {
        return Err("Only ordinary SQLite tables are supported".into());
    }
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let columns = sqlx::query("SELECT name FROM pragma_table_info(?)")
        .bind(&spec.table)
        .fetch_all(&mut db)
        .await
        .map_err(|e| e.to_string())?;
    if spec
        .columns
        .iter()
        .any(|name| !columns.iter().any(|c| c.get::<String, _>("name") == *name))
    {
        return Err("Source schema changed; propose a new specification".into());
    }
    let rows = sqlx::query(&format!(
        "SELECT {} FROM {} LIMIT 1001",
        spec.columns
            .iter()
            .map(|s| quote(s))
            .collect::<Vec<_>>()
            .join(","),
        quote(&spec.table)
    ))
    .fetch_all(&mut db)
    .await
    .map_err(|e| e.to_string())?;
    if rows.len() > 1000 {
        return Err(
            "This extraction exceeds 1000 records. No partial extraction will be approved".into(),
        );
    }
    let mut output = vec![];
    let mut bytes = 0;
    for row in rows {
        let mut object = serde_json::Map::new();
        for (i, c) in row.columns().iter().enumerate() {
            let raw = row.try_get_raw(i).map_err(|e| e.to_string())?;
            let value = if raw.is_null() {
                Value::Null
            } else {
                match raw.type_info().name() {
                    "INTEGER" => json!(row.try_get::<i64, _>(i).map_err(|e| e.to_string())?),
                    "REAL" => {
                        let value = row.try_get::<f64, _>(i).map_err(|e| e.to_string())?;
                        if !value.is_finite() {
                            return Err("Non-finite source number".into());
                        }
                        json!(value)
                    }
                    "TEXT" => json!(row.try_get::<String, _>(i).map_err(|e| e.to_string())?),
                    "BLOB" => {
                        let blob = row.try_get::<Vec<u8>, _>(i).map_err(|e| e.to_string())?;
                        json!({"encoding":"hex","value":blob.iter().map(|b|format!("{b:02x}")).collect::<String>()})
                    }
                    _ => return Err("Unsupported SQLite value type".into()),
                }
            };
            if value.to_string().len() > 16384 {
                return Err(
                    "Source cell exceeds 16 KiB. No truncation is allowed in approved extraction"
                        .into(),
                );
            }
            object.insert(c.name().into(), value);
        }
        let record = Value::Object(object);
        bytes += record.to_string().len();
        if bytes > 1024 * 1024 {
            return Err("Extraction exceeds the 1 MiB artifact limit".into());
        }
        output.push(record);
    }
    db.close().await.map_err(|e| e.to_string())?;
    Ok(output)
}
#[tauri::command]
pub async fn discovery_propose_specification(
    case_database_path: String,
    candidate_id: String,
) -> Result<Value, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let candidate = research::candidate(&pool, &candidate_id).await?;
    let path: String = candidate.get("path");
    let table: String = candidate.get("table_name");
    if candidate.get::<i64, _>("size") > 64 * 1024 * 1024 {
        return Err("Source exceeds validation size limit".into());
    }
    let tables = sqlite::inspect(std::path::Path::new(&path)).await?;
    let columns = tables
        .into_iter()
        .find(|t| t.name == table && t.kind == "table")
        .ok_or("Select an ordinary SQLite table")?
        .columns
        .into_iter()
        .map(|c| c.name)
        .collect::<Vec<_>>();
    if columns.len() > 128 {
        return Err("Table exceeds the 128-column extraction limit".into());
    }
    let spec = Specification {
        version: 1,
        candidate_id: candidate_id.clone(),
        source_file_id: candidate.get("file_id"),
        table,
        columns,
        source_hash: digest(&path).await?,
        transformation: "identity".into(),
        semantics: "Raw source table values. No timestamp conversion or inferred field meaning."
            .into(),
    };
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO discovery_specifications VALUES(?,?,?,NULL,'Proposed',?)")
        .bind(&id)
        .bind(&candidate_id)
        .bind(serde_json::to_string(&spec).map_err(|e| e.to_string())?)
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;
    research::audit(&pool, "Propose declarative extraction", &id).await?;
    Ok(json!({"id":id,"specification":spec,"status":"Proposed"}))
}
#[tauri::command]
pub async fn discovery_validate_specification(
    case_database_path: String,
    specification_id: String,
) -> Result<Value, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let raw: String = sqlx::query_scalar(
        "SELECT spec_json FROM discovery_specifications WHERE id=? AND status<>'Approved'",
    )
    .bind(&specification_id)
    .fetch_optional(&pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("Proposal not available for validation")?;
    let spec: Specification = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let row = research::candidate(&pool, &spec.candidate_id).await?;
    if row.get::<String, _>("file_id") != spec.source_file_id
        || row.get::<String, _>("table_name") != spec.table
    {
        return Err("Specification source does not match its candidate".into());
    }
    let path: String = row.get("path");
    if digest(&path).await? != spec.source_hash {
        return Err("Source changed since proposal; no validation performed".into());
    }
    let records = extract(&path, &spec).await?;
    if digest(&path).await? != spec.source_hash {
        return Err("Source changed during validation".into());
    }
    let validation = json!({"sourceHash":spec.source_hash,"sourceHashAlgorithm":"SHA-256 of database length (u64 big endian) and database bytes, then optional WAL length (u64 big endian) and WAL bytes","recordCount":records.len(),"sourceUnchanged":true,"schemaCompatible":true,"transformation":"identity","semanticsValidated":false,"limitations":["Validation confirms bounded deterministic extraction of raw fields, not application-specific field meaning.","No deleted records, WAL recovery beyond SQLite's live view, or unsupported encodings are claimed."]});
    sqlx::query("UPDATE discovery_specifications SET validation_json=?,status='Validation passed' WHERE id=?").bind(validation.to_string()).bind(&specification_id).execute(&pool).await.map_err(|e|e.to_string())?;
    research::audit(&pool, "Validate extraction", &specification_id).await?;
    Ok(
        json!({"id":specification_id,"validation":validation,"preview":records.into_iter().take(10).collect::<Vec<_>>()}),
    )
}
#[tauri::command]
pub async fn discovery_approve_specification(
    case_database_path: String,
    specification_id: String,
    examiner_notes: String,
) -> Result<String, String> {
    if examiner_notes.trim().is_empty() || examiner_notes.len() > 4096 {
        return Err("Record examiner review notes (1-4096 bytes)".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let raw: String = sqlx::query_scalar(
        "SELECT spec_json FROM discovery_specifications WHERE id=? AND status='Validation passed'",
    )
    .bind(&specification_id)
    .fetch_optional(&pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("Validate the proposal before approval")?;
    let spec: Specification = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let row = research::candidate(&pool, &spec.candidate_id).await?;
    if row.get::<String, _>("file_id") != spec.source_file_id
        || row.get::<String, _>("table_name") != spec.table
    {
        return Err("Specification source does not match its candidate".into());
    }
    let path: String = row.get("path");
    let datasource: String = row.get("datasource");
    if digest(&path).await? != spec.source_hash {
        return Err("Source changed since validation".into());
    }
    let mut records = extract(&path, &spec).await?;
    if digest(&path).await? != spec.source_hash {
        return Err("Source changed during extraction".into());
    }
    let case: String = sqlx::query_scalar("SELECT case_id FROM data_sources WHERE id=?")
        .bind(&datasource)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Candidate must resolve to a case datasource")?;
    crate::plugins::ensure_plugin_tables(&pool).await?;
    let plugin = format!("discovery-spec-{specification_id}");
    let job = uuid::Uuid::new_v4().to_string();
    let artifact = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let key_columns = sqlite::inspect(std::path::Path::new(&path))
        .await?
        .into_iter()
        .find(|t| t.name == spec.table)
        .map(|t| {
            t.columns
                .into_iter()
                .filter(|c| c.primary_key)
                .map(|c| c.name)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for record in &mut records {
        let keys = key_columns
            .iter()
            .map(|key| (key.clone(), record.get(key).cloned().unwrap_or(Value::Null)))
            .collect::<serde_json::Map<_, _>>();
        record["sources"] = json!([{"filePath":path,"provenance":{"sourceHash":spec.source_hash,"sourceHashAlgorithm":"SHA-256 of database length (u64 big endian) and database bytes, then optional WAL length (u64 big endian) and WAL bytes","table":spec.table,"primaryKey":keys,"specificationId":specification_id,"transformation":"identity"}}]);
    }
    let columns = spec
        .columns
        .iter()
        .map(|name| json!({"key":name,"label":name}))
        .chain(std::iter::once(json!({"key":"sources","label":"Sources"})))
        .collect::<Vec<_>>();
    let payload = json!({"kind":"custom_table","table":{"name":format!("Source table: {}",spec.table),"columns":columns,"rows":records},"discoveryProvenance":{"tables":[spec.table],"specificationId":specification_id,"sourceHash":spec.source_hash,"sourceHashAlgorithm":"SHA-256 of database length (u64 big endian) and database bytes, then optional WAL length (u64 big endian) and WAL bytes","examinerNotes":examiner_notes,"semanticInterpretation":"Raw field identity only"}});
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let changed=sqlx::query("UPDATE discovery_specifications SET status='Approved' WHERE id=? AND status='Validation passed'").bind(&specification_id).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    if changed.rows_affected() != 1 {
        return Err("This proposal has already been approved".into());
    }
    sqlx::query("INSERT INTO plugin_jobs(id,case_id,datasource_id,plugin_id,status,started_at,finished_at) VALUES(?,?,?,?,'complete',?,?)").bind(&job).bind(case).bind(&datasource).bind(&plugin).bind(&now).bind(&now).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    sqlx::query("INSERT INTO plugin_results(id,job_id,plugin_id,datasource_id,file_path,result_kind,label,payload,created_at) VALUES(?,?,?,?,?,'custom_table',?,?,?)").bind(&artifact).bind(job).bind(plugin).bind(datasource).bind(path).bind(format!("Source table: {}",spec.table)).bind(payload.to_string()).bind(now).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    sqlx::query("INSERT INTO discovery_events(session,action,subject,created_at) VALUES('review','Approve raw extraction',?,?)").bind(&specification_id).bind(chrono::Utc::now().to_rfc3339()).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(artifact)
}
