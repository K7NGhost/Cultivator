use super::{paths::Source, Worker};
use crate::{DirectoryEntry, EntryKind, FileViewEntriesPage};
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;

pub(super) async fn open(root: &std::path::Path, source: &Source) -> Result<SqlitePool, String> {
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(root.join(format!("{}.sqlite", source.version)))
                .create_if_missing(true)
                .busy_timeout(std::time::Duration::from_secs(30)),
        )
        .await
        .map_err(|e| e.to_string())?;
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS nodes(id INTEGER PRIMARY KEY,parent INTEGER,name TEXT NOT NULL,member TEXT NOT NULL,entry INTEGER,size INTEGER,modified INTEGER,directory INTEGER NOT NULL,children INTEGER NOT NULL DEFAULT 0);
      CREATE INDEX IF NOT EXISTS zip_parent ON nodes(parent,directory DESC,name COLLATE NOCASE,id);
      CREATE TABLE IF NOT EXISTS state(key TEXT PRIMARY KEY,value TEXT);").execute(&pool).await.map_err(|e| e.to_string())?;
    Ok(pool)
}
pub(super) async fn build(worker: &mut Worker) -> Result<(), String> {
    let complete: Option<String> =
        sqlx::query_scalar("SELECT value FROM state WHERE key='complete'")
            .fetch_optional(&worker.pool)
            .await
            .map_err(|e| e.to_string())?;
    if complete.as_deref() == Some(&worker.source.version) {
        return Ok(());
    }
    worker.open_archive()?;
    let archive = worker.archive.as_mut().ok_or("ZIP reader unavailable")?;
    if archive.len() > 2_000_000 {
        return Err("ZIP contains more than two million entries.".into());
    }
    let mut tx = worker.pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::raw_sql("DELETE FROM nodes; DELETE FROM state; INSERT INTO nodes(id,parent,name,member,directory) VALUES(0,NULL,'','',1);").execute(&mut *tx).await.map_err(|e| e.to_string())?;
    let mut directories = HashMap::from([(String::new(), 0i64)]);
    let mut batch = Vec::new();
    for entry in 0..archive.len() {
        let raw = archive.by_index_raw(entry).map_err(|e| e.to_string())?;
        let normalized = raw.name().replace('\\', "/");
        let parts: Vec<_> = normalized
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .collect();
        if parts.is_empty() {
            continue;
        }
        if parts.len() > 256 || normalized.len() > 32768 {
            return Err(
                "ZIP member path exceeds the supported 256 levels or 32768 characters.".into(),
            );
        }
        let directory = raw.is_dir();
        let modified = crate::plugins::zip_modified_time(&raw)
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|time| i64::try_from(time.as_millis()).ok());
        let mut parent = 0;
        let mut member = String::new();
        for (position, name) in parts.iter().enumerate() {
            if !member.is_empty() {
                member.push('/');
            }
            member.push_str(name);
            let is_directory = directory || position + 1 < parts.len();
            if is_directory {
                if let Some(id) = directories.get(&member) {
                    parent = *id;
                    continue;
                }
                let id: i64 = sqlx::query_scalar(
                    "INSERT INTO nodes(parent,name,member,directory) VALUES(?,?,?,1) RETURNING id",
                )
                .bind(parent)
                .bind(name)
                .bind(&member)
                .fetch_one(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                directories.insert(member.clone(), id);
                parent = id;
            } else {
                batch.push((
                    parent,
                    name.to_string(),
                    raw.name().to_string(),
                    entry as i64,
                    i64::try_from(raw.size()).map_err(|_| "ZIP member size is too large")?,
                    modified,
                ));
            }
        }
        if directory {
            sqlx::query("UPDATE nodes SET modified=? WHERE id=?")
                .bind(modified)
                .bind(parent)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
        if batch.len() >= 256 {
            insert_batch(&mut tx, std::mem::take(&mut batch)).await?;
        }
    }
    insert_batch(&mut tx, batch).await?;
    sqlx::query("UPDATE nodes SET children=(SELECT COUNT(*) FROM nodes c WHERE c.parent=nodes.id) WHERE directory=1").execute(&mut *tx).await.map_err(|e| e.to_string())?;
    worker.source.validate()?;
    sqlx::query("INSERT INTO state VALUES('complete',?)")
        .bind(&worker.source.version)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    // The persistent tree does not need the ZIP central directory resident in RAM.
    worker.archive = None;
    Ok(())
}
type Batch = Vec<(i64, String, String, i64, i64, Option<i64>)>;
async fn insert_batch(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    batch: Batch,
) -> Result<(), String> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut query = sqlx::QueryBuilder::new(
        "INSERT INTO nodes(parent,name,member,entry,size,modified,directory) ",
    );
    query.push_values(
        batch,
        |mut row, (parent, name, member, entry, size, modified)| {
            row.push_bind(parent)
                .push_bind(name)
                .push_bind(member)
                .push_bind(entry)
                .push_bind(size)
                .push_bind(modified)
                .push("0");
        },
    );
    query
        .build()
        .execute(&mut **tx)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) fn entry(source: &Source, row: &sqlx::sqlite::SqliteRow) -> DirectoryEntry {
    let directory = row.get::<i64, _>("directory") == 1;
    let name: String = row.get("name");
    let path = source.uri(row.get("id"), &name);
    DirectoryEntry {
        id: path.clone(),
        path,
        name,
        kind: if directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        size: (!directory).then(|| row.get::<i64, _>("size") as u64),
        modified_ms: row
            .get::<Option<i64>, _>("modified")
            .filter(|t| *t >= 0)
            .map(|t| t as u128),
        child_count: directory.then(|| row.get::<i64, _>("children") as usize),
        display_path: Some(format!(
            "{}!/{}",
            source.path.display(),
            row.get::<String, _>("member")
        )),
    }
}
pub(super) async fn describe(worker: &Worker, id: i64) -> Result<DirectoryEntry, String> {
    let row = sqlx::query("SELECT * FROM nodes WHERE id=?")
        .bind(id)
        .fetch_optional(&worker.pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("ZIP entry no longer exists")?;
    Ok(entry(&worker.source, &row))
}
pub(super) async fn page(
    worker: &Worker,
    parent: i64,
    offset: usize,
    limit: usize,
) -> Result<FileViewEntriesPage, String> {
    let directory = describe(worker, parent).await?;
    if !matches!(directory.kind, EntryKind::Directory) {
        return Err("Select a ZIP directory.".into());
    }
    let limit = limit.clamp(1, 1000);
    let total_count = directory.child_count.unwrap_or(0);
    let rows = sqlx::query("SELECT * FROM nodes WHERE parent=? ORDER BY directory DESC,name COLLATE NOCASE,id LIMIT ? OFFSET ?")
        .bind(parent).bind(limit as i64).bind(i64::try_from(offset).map_err(|_| "Invalid ZIP page offset")?).fetch_all(&worker.pool).await.map_err(|e| e.to_string())?;
    Ok(FileViewEntriesPage {
        entries: rows.iter().map(|r| entry(&worker.source, r)).collect(),
        total_count,
        offset,
        limit,
        has_next_page: offset.saturating_add(limit) < total_count,
    })
}

pub(super) async fn inventory(worker: &Worker, after: i64) -> Result<Vec<DirectoryEntry>, String> {
    let rows = sqlx::query("SELECT * FROM nodes WHERE directory=0 AND id>? ORDER BY id LIMIT 256")
        .bind(after)
        .fetch_all(&worker.pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.iter().map(|row| entry(&worker.source, row)).collect())
}

pub(super) async fn companions(worker: &Worker, node: i64) -> Result<Vec<DirectoryEntry>, String> {
    let row = sqlx::query("SELECT name,parent FROM nodes WHERE id=? AND directory=0")
        .bind(node)
        .fetch_optional(&worker.pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Unknown ZIP source")?;
    let name: String = row.get("name");
    let parent: i64 = row.get("parent");
    let rows =
        sqlx::query("SELECT * FROM nodes WHERE parent=? AND directory=0 AND name IN (?,?,?)")
            .bind(parent)
            .bind(format!("{name}-wal"))
            .bind(format!("{name}-shm"))
            .bind(format!("{name}-journal"))
            .fetch_all(&worker.pool)
            .await
            .map_err(|e| e.to_string())?;
    Ok(rows.iter().map(|r| entry(&worker.source, r)).collect())
}
