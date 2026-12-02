//! Direct, case-scoped evidence exploration. No discovery scan or parser is required.
use super::{profile, research, store};
use serde_json::{json, Value};
use sqlx::{Connection, Row};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
async fn ledger(database: &str) -> Result<sqlx::SqliteConnection, String> {
    let path = crate::indexing::engine_root(Path::new(database)).join("checkpoints.sqlite");
    if !path.is_file() {
        return Err("The filesystem index is not ready. This is independent of parsed artifacts and discovery candidates. Use request_filesystem_index, then check case_status; existing artifacts remain available through list_artifacts/read_artifact.".into());
    }
    sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .read_only(true),
    )
    .await
    .map_err(|e| e.to_string())
}
pub async fn authorized(database: &str, path: &str) -> Result<sqlx::sqlite::SqliteRow, String> {
    if path.is_empty()
        || path.len() > 32768
        || Path::new(path)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Use an exact source path returned by search_files or search_index stage 0; traversal is not allowed".into());
    }
    let mut index = ledger(database).await?;
    sqlx::query("SELECT source,size,fingerprint,data FROM items WHERE stage=0 AND key=? AND source=?").bind(path).bind(path).fetch_optional(&mut index).await.map_err(|e|e.to_string())?.ok_or("Path is not a current file in this case's filesystem inventory. Search the active case; arbitrary host paths are not allowed.".into())
}
pub async fn search(
    database: &str,
    query: &str,
    prefix: &str,
    after: &str,
    limit: usize,
) -> Result<Value, String> {
    if query.len() > 256
        || prefix.len() > 32768
        || after.len() > 32768
        || !(1..=100).contains(&limit)
    {
        return Err("Invalid file search bounds".into());
    }
    let mut index = ledger(database).await?;
    let prefix = prefix.trim_end_matches(['/', '\\']);
    let escaped = prefix
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let slash = format!("{escaped}/%");
    let backslash = format!("{escaped}\\\\%");
    let display="CASE WHEN json_valid(data) THEN COALESCE(json_extract(data,'$.member'),source) ELSE source END";
    let query_sql=format!("SELECT key,source,size,fingerprint,data,{display} AS display_path FROM items WHERE stage=0 AND key>? AND instr(lower(source||' '||({display})),lower(?))>0 AND (?='' OR source=? OR source LIKE ? ESCAPE '\\' OR source LIKE ? ESCAPE '\\' OR ({display})=? OR ({display}) LIKE ? ESCAPE '\\' OR ({display}) LIKE ? ESCAPE '\\') ORDER BY key LIMIT ?");
    let rows = sqlx::query(&query_sql)
        .bind(after)
        .bind(query)
        .bind(prefix)
        .bind(prefix)
        .bind(&slash)
        .bind(&backslash)
        .bind(prefix)
        .bind(&slash)
        .bind(&backslash)
        .bind((limit + 1) as i64)
        .fetch_all(&mut index)
        .await
        .map_err(|e| e.to_string())?;
    let more = rows.len() > limit;
    let files=rows.iter().take(limit).map(|r|{let display:String=r.get("display_path");let parent=display.rsplit_once(['/', '\\']).map(|(parent,_)|parent.to_string());json!({"path":r.get::<String,_>("source"),"displayPath":display,"parentPath":parent,"size":r.get::<i64,_>("size"),"inventoryFingerprint":r.get::<String,_>("fingerprint"),"metadata":serde_json::from_str::<Value>(r.get("data")).unwrap_or_default()})}).collect::<Vec<_>>();
    let next = if more {
        files
            .last()
            .and_then(|v| v["path"].as_str())
            .map(str::to_owned)
    } else {
        None
    };
    Ok(
        json!({"collection":"filesystem_inventory","files":files,"nextAfter":next,"hasMore":more,"discoveryScanRequired":false,"notes":["These are source files, not parsed artifacts or discovery candidates.","The query is one literal substring of the path; use focused filenames, package names or directory names. after is the previous nextAfter cursor."]}),
    )
}
pub async fn read(
    database: &str,
    path: &str,
    offset: u64,
    length: usize,
    materialize: bool,
    stop: Arc<AtomicBool>,
) -> Result<Value, String> {
    if length == 0 || length > 65536 || offset > 9_007_199_254_740_991 {
        return Err("Read 1-65536 bytes at a valid byte offset".into());
    }
    let record = authorized(database, path).await?;
    let size = record.get::<i64, _>("size").max(0) as u64;
    let fingerprint: String = record.get("fingerprint");
    let source = path.to_string();
    let bytes = tokio::task::spawn_blocking(move || {
        read_range(&source, offset, length, materialize, &stop)
    })
    .await
    .map_err(|e| e.to_string())??;
    let text = std::str::from_utf8(&bytes).ok().map(str::to_owned);
    let next = offset.saturating_add(bytes.len() as u64);
    Ok(
        json!({"sourcePath":path,"inventoryFingerprint":fingerprint,"offset":offset,"bytesRead":bytes.len(),"indexedSize":size,"nextOffset":next,"eof":bytes.len()<length||next>=size,"hex":bytes.iter().map(|v|format!("{v:02x}")).collect::<String>(),"utf8":text,"utf8Valid":text.is_some(),"limitations":["Offsets are original source bytes. Indexed size/fingerprint reflect the last filesystem scan, not a fresh whole-file hash.","UTF-8 may be unavailable for binary data or windows splitting a character. Hex always preserves the read bytes."]}),
    )
}
fn read_range(
    path: &str,
    offset: u64,
    length: usize,
    materialize: bool,
    stop: &AtomicBool,
) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    if stop.load(Ordering::Relaxed) {
        return Err("File read cancelled".into());
    }
    let source = Path::new(path);
    let mut bytes = if crate::zip_browser::is_virtual(source)
        && offset.saturating_add(length as u64) <= 16 * 1024 * 1024
    {
        let all = crate::evidence::read_prefix(source, offset as usize + length)?;
        all.get(offset as usize..).unwrap_or(&[]).to_vec()
    } else {
        let mut reader = if crate::zip_browser::is_virtual(source) {
            if !materialize {
                return Err("Seeking beyond the first 16 MiB of a ZIP member requires materialize=true. This stages only that selected member (existing 512 MiB limit), never the whole archive.".into());
            }
            let local =
                crate::evidence::ensure_local_checked(source, &|| stop.load(Ordering::Relaxed))?;
            crate::evidence::EvidenceReader::open(&local)?
        } else {
            crate::evidence::EvidenceReader::open(source)?
        };
        reader
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        let mut data = vec![];
        reader
            .take(length as u64)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        data
    };
    bytes.truncate(length);
    if stop.load(Ordering::Relaxed) {
        return Err("File read cancelled".into());
    }
    Ok(bytes)
}
pub fn strings(bytes: &[u8], offset: u64, minimum: usize) -> Vec<Value> {
    let mut values = vec![];
    let mut start = 0;
    for end in 0..=bytes.len() {
        if end == bytes.len() || !(bytes[end].is_ascii_graphic() || bytes[end] == b' ') {
            if end - start >= minimum && values.len() < 100 {
                let length = (end - start).min(512);
                values.push(json!({"encoding":"ASCII","offset":offset+start as u64,"byteLength":length,"text":String::from_utf8_lossy(&bytes[start..start+length]),"truncated":end-start>length}));
            }
            start = end + 1;
        }
    }
    for (label, little) in [("UTF-16LE", true), ("UTF-16BE", false)] {
        for alignment in 0..2 {
            let mut start = alignment;
            let mut codes = vec![];
            let mut cursor = alignment;
            while cursor + 1 < bytes.len() {
                let pair = [bytes[cursor], bytes[cursor + 1]];
                let unit = if little {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                };
                if unit >= 32 && unit != 127 && unit != 0xfffe && unit != 0xffff {
                    codes.push(unit);
                } else {
                    if codes.len() >= minimum
                        && values.len() < 200
                        && (codes.iter().filter(|&&c| c < 128).count() * 4 >= codes.len()
                            || bytes.starts_with(b"\xff\xfe")
                            || bytes.starts_with(b"\xfe\xff"))
                    {
                        if let Ok(text) = String::from_utf16(&codes) {
                            if text.chars().all(|c| !c.is_control())
                                && text.chars().any(|c| c.is_alphanumeric())
                            {
                                values.push(json!({"encoding":label,"offset":offset+start as u64,"byteLength":codes.len()*2,"text":text,"truncated":false,"interpretation":"Encoding candidate; verify against the bytes and context"}));
                            }
                        }
                    }
                    codes.clear();
                    start = cursor + 2;
                }
                cursor += 2;
                if codes.len() >= 256 {
                    if values.len() < 200
                        && (codes.iter().filter(|&&c| c < 128).count() * 4 >= codes.len()
                            || bytes.starts_with(b"\xff\xfe")
                            || bytes.starts_with(b"\xfe\xff"))
                    {
                        if let Ok(text) = String::from_utf16(&codes) {
                            values.push(json!({"encoding":label,"offset":offset+start as u64,"byteLength":codes.len()*2,"text":text,"truncated":true,"interpretation":"Encoding candidate; may be binary coincidence"}));
                        }
                    }
                    codes.clear();
                    start = cursor;
                }
            }
            if codes.len() >= minimum
                && values.len() < 200
                && (codes.iter().filter(|&&c| c < 128).count() * 4 >= codes.len()
                    || bytes.starts_with(b"\xff\xfe")
                    || bytes.starts_with(b"\xfe\xff"))
            {
                if let Ok(text) = String::from_utf16(&codes) {
                    values.push(json!({"encoding":label,"offset":offset+start as u64,"byteLength":codes.len()*2,"text":text,"truncated":false,"interpretation":"Encoding candidate; verify against bytes"}));
                }
            }
        }
    }
    values.sort_by_key(|v| v["offset"].as_u64().unwrap_or(0));
    values
}
pub async fn inspect(
    database: &str,
    path: &str,
    offset: u64,
    length: usize,
    materialize: bool,
    stop: Arc<AtomicBool>,
    minimum: usize,
) -> Result<Value, String> {
    if !(1..=64).contains(&minimum) {
        return Err("minimumLength must be 1-64".into());
    }
    let read = read(database, path, offset, length, materialize, stop).await?;
    let hex = read["hex"].as_str().ok_or("Read bytes unavailable")?;
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut profile = profile::analyze(&bytes, read["indexedSize"].as_u64().unwrap_or(0));
    for indicator in &mut profile.indicators {
        indicator.byte_offset = indicator.byte_offset.saturating_add(offset as usize);
    }
    for s in &mut profile.strings {
        s.byte_offset = s.byte_offset.saturating_add(offset as usize);
    }
    Ok(
        json!({"collection":"source_file_observations","sourcePath":path,"inventoryFingerprint":read["inventoryFingerprint"],"offset":offset,"bytesRead":bytes.len(),"nextOffset":read["nextOffset"],"eof":read["eof"],"profile":profile,"strings":strings(&bytes,offset,minimum),"limitations":["A bounded window, not a whole-file analysis. Continue at nextOffset or choose other offsets. Window boundaries can split strings.","UTF-16 strings and numeric/date patterns are candidates, not established semantics. Discovery inventory is not required."]}),
    )
}
pub async fn database(database: &str, path: &str, table: Option<&str>) -> Result<Value, String> {
    let record = authorized(database, path).await?;
    if record.get::<i64, _>("size") > 64 * 1024 * 1024 {
        return Err("SQLite inspection is limited to 64 MiB sources".into());
    }
    let header = crate::evidence::read_prefix(Path::new(path), 16)?;
    if header != b"SQLite format 3\0" {
        return Err("This source is not identified as SQLite; use inspect_file/read_file for binary, logs and other formats".into());
    }
    if let Some(table) = table {
        if table.is_empty() || table.len() > 1024 {
            return Err("Invalid table name".into());
        }
        Ok(
            json!({"sourcePath":path,"table":table,"records":super::research::sample(Path::new(path),table,20).await?,"limitations":["At most 20 rows / 16 columns. Source samples may truncate cells. No field meaning is verified."]}),
        )
    } else {
        Ok(
            json!({"sourcePath":path,"tables":super::sqlite::inspect(Path::new(path)).await?,"discoveryScanRequired":false}),
        )
    }
}
pub async fn propose(
    database: &str,
    path: &str,
    locator: &str,
    observations: Vec<String>,
) -> Result<Value, String> {
    if locator.trim().is_empty()
        || locator.len() > 512
        || observations.is_empty()
        || observations.len() > 20
        || observations.iter().any(|s| s.len() > 2048)
    {
        return Err("Supply a source locator and 1-20 bounded observations".into());
    }
    let record = authorized(database, path).await?;
    let pool = crate::plugins::open_case_database(database).await?;
    store::ensure(&pool).await?;
    let metadata: Value = serde_json::from_str(record.get("data")).unwrap_or_default();
    let source_scope = metadata["archive"].as_str().unwrap_or(path);
    let has_sources: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='data_sources')")
            .fetch_one(&pool)
            .await
            .map_err(|e| e.to_string())?;
    let mut datasource = "Unknown datasource".to_string();
    if has_sources {
        let has_paths: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='data_source_paths')",
        )
        .fetch_one(&pool)
        .await
        .map_err(|e| e.to_string())?;
        let query = if has_paths {
            "SELECT id,path FROM data_sources UNION SELECT data_source_id AS id,path FROM data_source_paths"
        } else {
            "SELECT id,path FROM data_sources"
        };
        let rows = sqlx::query(query)
            .fetch_all(&pool)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(row) = rows
            .iter()
            .filter(|row| super::contains(row.get("path"), source_scope))
            .max_by_key(|row| row.get::<String, _>("path").len())
        {
            datasource = row.get("id");
        }
    }
    let file_id = super::id(path);
    let candidate_id = super::id(&format!("{file_id}:{locator}"));
    let now = chrono::Utc::now().to_rfc3339();
    let fingerprint: String = record.get("fingerprint");
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO discovery_files(id,path,datasource,fingerprint,size,format,coverage,schema_json,observed_at,metadata_json) VALUES(?,?,?,?,?,'Not profiled','Coverage unknown','[]',?,?) ON CONFLICT(id) DO UPDATE SET present=1").bind(&file_id).bind(path).bind(datasource).bind(fingerprint).bind(record.get::<i64,_>("size")).bind(&now).bind(record.get::<String,_>("data")).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    sqlx::query("INSERT INTO discovery_candidates(id,file_id,table_name,coverage,updated_at,observations,kind) VALUES(?,?,?,'Coverage unknown',?,?,'File observation') ON CONFLICT(id) DO UPDATE SET observations=excluded.observations,active=1,updated_at=excluded.updated_at").bind(&candidate_id).bind(&file_id).bind(locator).bind(now).bind(json!(observations).to_string()).execute(&mut *tx).await.map_err(|e|e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    research::audit(&pool, "Propose unverified file observation", &candidate_id).await?;
    Ok(
        json!({"candidateId":candidate_id,"fileId":file_id,"sourcePath":path,"structureLocator":locator,"kind":"File observation","status":"Unverified source observation; no artifact semantics or parser absence established"}),
    )
}
