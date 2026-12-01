use super::Worker;
use sqlx::Row;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

impl Worker {
    pub(super) fn open_archive(&mut self) -> Result<(), String> {
        self.source.validate()?;
        if self.archive.is_none() {
            self.archive = Some(
                zip::ZipArchive::new(crate::evidence::EvidenceReader::open(&self.source.path)?)
                    .map_err(|e| format!("Could not read ZIP directory: {e}"))?,
            );
        }
        Ok(())
    }
}
async fn record(worker: &Worker, id: i64) -> Result<sqlx::sqlite::SqliteRow, String> {
    sqlx::query("SELECT * FROM nodes WHERE id=? AND directory=0")
        .bind(id)
        .fetch_optional(&worker.pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Select a ZIP member file.".into())
}
pub(super) async fn prefix(worker: &mut Worker, id: i64, count: usize) -> Result<Vec<u8>, String> {
    let row = record(worker, id).await?;
    worker.open_archive()?;
    let file = worker
        .archive
        .as_mut()
        .ok_or("ZIP reader unavailable")?
        .by_index(row.get::<i64, _>("entry") as usize)
        .map_err(|e| format!("Cannot read ZIP member: {e}"))?;
    let mut bytes = Vec::new();
    file.take(count as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    worker.source.validate()?;
    Ok(bytes)
}
fn safe_name(name: &str) -> String {
    // ZIP names never become host paths. Each indexed node gets its own folder.
    let name: String = name
        .chars()
        .map(|c| {
            if c < ' ' || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(180)
        .collect();
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "member".into()
    } else {
        format!("member-{name}")
    }
}
fn stage(
    worker: &mut Worker,
    entry: usize,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("ZIP extraction cancelled".into());
    }
    worker.open_archive()?;
    let mut input = worker
        .archive
        .as_mut()
        .ok_or("ZIP reader unavailable")?
        .by_index(entry)
        .map_err(|e| {
            format!("Cannot open ZIP member (encrypted archives require a password): {e}")
        })?;
    const MAX_STAGED_BYTES: u64 = 512 * 1024 * 1024;
    if input.size() > MAX_STAGED_BYTES {
        return Err("This ZIP member exceeds the 512 MiB preview limit. Its metadata remains available in the tree.".into());
    }
    let expected = input.size();
    if let Ok(metadata) = fs::symlink_metadata(target) {
        if metadata.file_type().is_file() && metadata.len() == expected {
            return Ok(());
        }
        return Err("ZIP working copy differs from indexed metadata. Clear its working cache before retrying.".into());
    }
    let parent = target.parent().ok_or("Missing ZIP working directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| e.to_string())?;
        let mut buffer = [0u8; 65536];
        let mut written = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("ZIP extraction cancelled".into());
            }
            let count = input
                .read(&mut buffer)
                .map_err(|e| format!("Read ZIP member: {e}"))?;
            if count == 0 {
                break;
            }
            written += count as u64;
            if written > expected || written > MAX_STAGED_BYTES {
                return Err("ZIP member exceeds its indexed size.".into());
            }
            output
                .write_all(&buffer[..count])
                .map_err(|e| e.to_string())?;
        }
        if written != expected {
            return Err("ZIP member length does not match its metadata.".into());
        }
        drop(output);
        worker.source.validate()?;
        fs::rename(&temporary, target).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
pub(super) async fn extract(
    worker: &mut Worker,
    id: i64,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let row = record(worker, id).await?;
    let name: String = row.get("name");
    let folder = worker
        .root
        .join("members")
        .join(&worker.source.version)
        .join(id.to_string());
    let target = folder.join(safe_name(&name));
    stage(worker, row.get::<i64, _>("entry") as usize, &target, cancel)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let sibling = sqlx::query(
            "SELECT entry FROM nodes WHERE parent=? AND name=? AND directory=0 ORDER BY id LIMIT 1",
        )
        .bind(row.get::<i64, _>("parent"))
        .bind(format!("{name}{suffix}"))
        .fetch_optional(&worker.pool)
        .await
        .map_err(|e| e.to_string())?;
        if let Some(sibling) = sibling {
            stage(
                worker,
                sibling.get::<i64, _>("entry") as usize,
                &folder.join(format!("{}{suffix}", safe_name(&name))),
                cancel,
            )?;
        }
    }
    Ok(target)
}
