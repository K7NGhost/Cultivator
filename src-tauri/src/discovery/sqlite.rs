use serde::{Deserialize, Serialize};
use sqlx::{Connection, Row, SqliteConnection};
use std::path::Path;
#[derive(Clone, Serialize, Deserialize)]
pub struct Table {
    pub name: String,
    pub kind: String,
    pub columns: Vec<Column>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub declared_type: String,
    pub primary_key: bool,
}
pub async fn snapshot(path: &Path) -> Result<(tempfile::TempDir, SqliteConnection), String> {
    let (local, wal) = source_files(path)?;
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let working = if wal.exists() {
        let target = temporary.path().join("source.sqlite");
        for (source, dest) in [
            (local.clone(), target.clone()),
            (
                wal,
                std::path::PathBuf::from(format!("{}-wal", target.display())),
            ),
        ] {
            if std::fs::metadata(&source).map_err(|e| e.to_string())?.len() > 64 * 1024 * 1024 {
                return Err("WAL working copy exceeds the 64 MiB per-file limit".into());
            }
            std::fs::copy(source, dest).map_err(|e| e.to_string())?;
        }
        target
    } else {
        local
    };
    let immutable = !std::path::PathBuf::from(format!("{}-wal", working.display())).exists();
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&working)
        .read_only(true)
        .immutable(immutable)
        .pragma("query_only", "ON")
        .pragma("trusted_schema", "OFF")
        .busy_timeout(std::time::Duration::from_secs(2));
    let db = SqliteConnection::connect_with(&options)
        .await
        .map_err(|e| e.to_string())?;
    Ok((temporary, db))
}
pub async fn inspect(path: &Path) -> Result<Vec<Table>, String> {
    let (_temporary, mut db) = snapshot(path).await?;
    let rows=sqlx::query("SELECT name,type FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT 257").fetch_all(&mut db).await.map_err(|e|e.to_string())?;
    if rows.len() > 256 {
        return Err("Database exceeds the 256-structure inspection limit".into());
    }
    let mut tables = Vec::new();
    for row in rows {
        let name: String = row.get("name");
        let columns = sqlx::query("SELECT name,type,pk FROM pragma_table_info(?) LIMIT 513")
            .bind(&name)
            .fetch_all(&mut db)
            .await
            .map_err(|e| e.to_string())?;
        if columns.len() > 512 {
            return Err("Table exceeds the 512-column inspection limit".into());
        }
        tables.push(Table {
            name,
            kind: row.get("type"),
            columns: columns
                .into_iter()
                .map(|c| Column {
                    name: c.get("name"),
                    declared_type: c.get("type"),
                    primary_key: c.get::<i64, _>("pk") > 0,
                })
                .collect(),
        });
    }
    if serde_json::to_vec(&tables)
        .map_err(|e| e.to_string())?
        .len()
        > 262144
    {
        return Err("Schema exceeds the 256 KiB inspection output limit".into());
    }
    db.close().await.map_err(|e| e.to_string())?;
    Ok(tables)
}

pub fn source_files(path: &Path) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let local = crate::evidence::ensure_family(path, &std::sync::atomic::AtomicBool::new(false))?;
    let wal = crate::zip_browser::companions(path)?
        .into_iter()
        .find(|(suffix, _)| suffix == "-wal")
        .map(|(_, path)| path)
        .unwrap_or_else(|| std::path::PathBuf::from(format!("{}-wal", local.display())));
    Ok((local, wal))
}
