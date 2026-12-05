use super::{research, sqlite, store};
use serde_json::{json, Value};
use sqlx::Row;
#[tauri::command]
pub async fn discovery_compare(
    case_database_path: String,
    before_file_id: String,
    after_file_id: String,
    action: String,
) -> Result<Value, String> {
    if before_file_id == after_file_id || action.trim().is_empty() || action.len() > 2048 {
        return Err("Select different source files and describe the controlled action".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let before = research::file(&pool, &before_file_id).await?;
    let after = research::file(&pool, &after_file_id).await?;
    let before_path: String = before.get("path");
    let after_path: String = after.get("path");
    let left = before_path.clone();
    let right = after_path.clone();
    let (a, b) = tokio::task::spawn_blocking(move || {
        Ok::<_, String>((
            crate::evidence::read_prefix(std::path::Path::new(&left), 65536)?,
            crate::evidence::read_prefix(std::path::Path::new(&right), 65536)?,
        ))
    })
    .await
    .map_err(|e| e.to_string())??;
    let mut changes = vec![];
    let mut start = None;
    for i in 0..a.len().max(b.len()) {
        if a.get(i) != b.get(i) {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(first) = start.take() {
            changes.push(json!({"offset":first,"length":i-first}));
            if changes.len() >= 128 {
                break;
            }
        }
    }
    if changes.len() < 128 {
        if let Some(first) = start {
            changes.push(json!({"offset":first,"length":a.len().max(b.len())-first}));
        }
    }
    let mut structures = vec![];
    if a.starts_with(b"SQLite format 3\0")
        && b.starts_with(b"SQLite format 3\0")
        && before.get::<i64, _>("size") <= 64 * 1024 * 1024
        && after.get::<i64, _>("size") <= 64 * 1024 * 1024
    {
        let left = sqlite::inspect(std::path::Path::new(&before_path)).await?;
        let right = sqlite::inspect(std::path::Path::new(&after_path)).await?;
        let names = left
            .iter()
            .chain(right.iter())
            .map(|t| t.name.clone())
            .collect::<std::collections::BTreeSet<_>>();
        for name in names {
            let old = left.iter().find(|t| t.name == name);
            let new = right.iter().find(|t| t.name == name);
            let state = match (old, new) {
                (None, _) => "Added structure",
                (_, None) => "Removed structure",
                (Some(old), Some(new))
                    if serde_json::to_value(old).unwrap() != serde_json::to_value(new).unwrap() =>
                {
                    "Schema changed"
                }
                _ => "Schema unchanged",
            };
            let mut comparison =
                json!({"table":name,"state":state,"recordComparison":"Not performed"});
            if let (Some(old), Some(new)) = (old, new) {
                let keys = old
                    .columns
                    .iter()
                    .filter(|c| c.primary_key)
                    .map(|c| c.name.clone())
                    .collect::<Vec<_>>();
                if old.kind == "table"
                    && new.kind == "table"
                    && !keys.is_empty()
                    && serde_json::to_value(old).unwrap() == serde_json::to_value(new).unwrap()
                {
                    let left = identity_records(&before_path, old).await;
                    let right = identity_records(&after_path, new).await;
                    if let (Ok(left), Ok(right)) = (left, right) {
                        let index = |records: Vec<Value>| -> Result<
                            std::collections::BTreeMap<String, Value>,
                            String,
                        > {
                            let mut map = std::collections::BTreeMap::new();
                            for record in records {
                                let key = json!(keys
                                    .iter()
                                    .map(|k| record.get(k).cloned().unwrap_or(Value::Null))
                                    .collect::<Vec<_>>())
                                .to_string();
                                if map.insert(key, record).is_some() {
                                    return Err("Duplicate primary-key representation".into());
                                }
                            }
                            Ok(map)
                        };
                        if let (Ok(left), Ok(right)) = (index(left), index(right)) {
                            let inserted = right.keys().filter(|k| !left.contains_key(*k)).count();
                            let removed = left.keys().filter(|k| !right.contains_key(*k)).count();
                            let modified = left
                                .iter()
                                .filter(|(k, v)| right.get(*k).is_some_and(|value| value != *v))
                                .count();
                            comparison["recordComparison"] = json!({"method":"Exact primary-key comparison of complete bounded tables","inserted":inserted,"removed":removed,"modified":modified,"beforeRecords":left.len(),"afterRecords":right.len()});
                        }
                    }
                }
            }
            structures.push(comparison);
        }
    }
    let result = json!({"before":{"fileId":before_file_id,"path":before_path,"fingerprint":before.get::<String,_>("fingerprint")},"after":{"fileId":after_file_id,"path":after_path,"fingerprint":after.get::<String,_>("fingerprint")},"controlledAction":action,"prefixBytesCompared":a.len().max(b.len()),"prefixEqual":a==b,"binaryDifferenceRanges":changes,"structures":structures,"limitations":["Binary comparison is restricted to the first 64 KiB and 128 changed ranges; equal prefixes do not establish equal files.","Record comparisons require identical ordinary-table schemas, explicit primary keys, at most 1000 rows and 1 MiB bounded output. Not performed means comparison was unavailable, not that no records changed.","A temporal association with the controlled action does not establish causation. Repeat experiments to distinguish background activity."]});
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO discovery_comparisons VALUES(?,?,?)")
        .bind(&id)
        .bind(result.to_string())
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;
    research::audit(&pool, "Compare controlled extractions", &id).await?;
    Ok(json!({"id":id,"comparison":result}))
}
async fn identity_records(path: &str, table: &sqlite::Table) -> Result<Vec<Value>, String> {
    let spec = super::specification::Specification {
        version: 1,
        candidate_id: String::new(),
        source_file_id: String::new(),
        table: table.name.clone(),
        columns: table.columns.iter().map(|c| c.name.clone()).collect(),
        source_hash: String::new(),
        transformation: "identity".into(),
        semantics: String::new(),
    };
    super::specification::extract(path, &spec).await
}
