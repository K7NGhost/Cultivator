//! Persistent ZIP directory metadata with lazy browsing and selected-member staging.
mod index;
mod paths;
mod reading;
#[cfg(test)]
mod tests;
use crate::{DirectoryEntry, FileViewEntriesPage};
pub(crate) use paths::{is_virtual, is_zip};
use paths::{Location, Source};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::Duration,
};

static ROOT: OnceLock<PathBuf> = OnceLock::new();
// Expanding many ZIPs must not parse/decompress all of them concurrently.
// Only background archive workers take this gate; cached directory reads do not.
static ZIP_IO: Mutex<()> = Mutex::new(());
fn serial_io<T>(operation: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let _guard = ZIP_IO.lock().map_err(|e| e.to_string())?;
    operation()
}
pub(crate) fn initialize(root: PathBuf) {
    let _ = ROOT.set(root);
}
fn root() -> PathBuf {
    ROOT.get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("cultivator-zip-browser"))
}
struct Worker {
    source: Source,
    pool: sqlx::SqlitePool,
    archive: Option<zip::ZipArchive<crate::evidence::EvidenceReader>>,
    root: PathBuf,
}
enum Operation {
    Companions(
        i64,
        mpsc::Sender<Result<Vec<crate::DirectoryEntry>, String>>,
    ),
    Inventory(
        i64,
        mpsc::Sender<Result<Vec<crate::DirectoryEntry>, String>>,
    ),
    Page(
        i64,
        usize,
        usize,
        mpsc::Sender<Result<FileViewEntriesPage, String>>,
    ),
    Describe(i64, mpsc::Sender<Result<DirectoryEntry, String>>),
    Extract(i64, Arc<AtomicBool>, mpsc::Sender<Result<PathBuf, String>>),
    Prefix(i64, usize, mpsc::Sender<Result<Vec<u8>, String>>),
}
struct Slot {
    version: String,
    sender: mpsc::Sender<Operation>,
}
static WORKERS: OnceLock<Mutex<HashMap<PathBuf, Slot>>> = OnceLock::new();
fn worker(source: Source) -> Result<mpsc::Sender<Operation>, String> {
    let mut workers = WORKERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|e| e.to_string())?;
    if let Some(slot) = workers.get(&source.path) {
        if slot.version == source.version {
            return Ok(slot.sender.clone());
        }
    }
    let (sender, receiver) = mpsc::channel();
    let cache_root = root();
    let key = source.path.clone();
    let version = source.version.clone();
    std::thread::Builder::new()
        .name("zip-browser".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(_) => return,
            };
            let mut prepared = serial_io(|| {
                runtime.block_on(async {
                    let pool = index::open(&cache_root, &source).await?;
                    let mut worker = Worker {
                        source,
                        pool,
                        archive: None,
                        root: cache_root,
                    };
                    index::build(&mut worker).await?;
                    Ok::<_, String>(worker)
                })
            });
            while let Ok(operation) = receiver.recv_timeout(Duration::from_secs(30)) {
                match (&mut prepared, operation) {
                    (Err(error), Operation::Companions(_, reply)) => {
                        let _ = reply.send(Err(error.clone()));
                    }
                    (Ok(worker), Operation::Companions(node, reply)) => {
                        let _ = reply.send(runtime.block_on(index::companions(worker, node)));
                    }
                    (Err(error), Operation::Inventory(_, reply)) => {
                        let _ = reply.send(Err(error.clone()));
                    }
                    (Ok(worker), Operation::Inventory(after, reply)) => {
                        let _ = reply.send(
                            worker
                                .source
                                .validate()
                                .and_then(|()| runtime.block_on(index::inventory(worker, after))),
                        );
                    }
                    (Err(error), Operation::Page(_, _, _, reply)) => {
                        let _ = reply.send(Err(error.clone()));
                    }
                    (Err(error), Operation::Describe(_, reply)) => {
                        let _ = reply.send(Err(error.clone()));
                    }
                    (Err(error), Operation::Extract(_, _, reply)) => {
                        let _ = reply.send(Err(error.clone()));
                    }
                    (Err(error), Operation::Prefix(_, _, reply)) => {
                        let _ = reply.send(Err(error.clone()));
                    }
                    (Ok(worker), Operation::Page(id, offset, limit, reply)) => {
                        let _ = reply.send(worker.source.validate().and_then(|()| {
                            runtime.block_on(index::page(worker, id, offset, limit))
                        }));
                    }
                    (Ok(worker), Operation::Describe(id, reply)) => {
                        let _ = reply.send(
                            worker
                                .source
                                .validate()
                                .and_then(|()| runtime.block_on(index::describe(worker, id))),
                        );
                    }
                    // Open a ZIP reader only when a member is actually requested.
                    (Ok(worker), Operation::Extract(id, cancel, reply)) => {
                        let _ = reply.send(serial_io(|| {
                            runtime.block_on(reading::extract(worker, id, &cancel))
                        }));
                    }
                    (Ok(worker), Operation::Prefix(id, count, reply)) => {
                        let _ = reply.send(serial_io(|| {
                            runtime.block_on(reading::prefix(worker, id, count))
                        }));
                    }
                }
            }
            if let Ok(worker) = prepared {
                runtime.block_on(worker.pool.close());
            }
        })
        .map_err(|e| e.to_string())?;
    if workers.len() >= 2 {
        workers.clear();
    }
    workers.insert(
        key,
        Slot {
            version,
            sender: sender.clone(),
        },
    );
    Ok(sender)
}
fn request<T>(
    location: Location,
    operation: impl Fn(mpsc::Sender<Result<T, String>>) -> Operation,
    cancelled: Option<&(dyn Fn() -> bool + Sync)>,
    stop: Option<&AtomicBool>,
) -> Result<T, String> {
    for _ in 0..2 {
        let source = Source::new(&location.source.path)?;
        if source.version != location.source.version {
            return Err("ZIP changed; reopen the archive.".into());
        }
        let sender = worker(source)?;
        let (reply, receive) = mpsc::channel();
        if sender.send(operation(reply)).is_err() {
            WORKERS
                .get_or_init(Default::default)
                .lock()
                .map_err(|e| e.to_string())?
                .remove(&location.source.path);
            continue;
        }
        loop {
            if cancelled.is_some_and(|cancel| cancel()) {
                if let Some(stop) = stop {
                    stop.store(true, Ordering::Relaxed);
                }
                return Err("ZIP extraction cancelled".into());
            }
            match receive.recv_timeout(Duration::from_millis(50)) {
                Ok(value) => return value,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    WORKERS
                        .get_or_init(Default::default)
                        .lock()
                        .map_err(|e| e.to_string())?
                        .remove(&location.source.path);
                    break;
                }
            }
        }
    }
    Err("ZIP browser is unavailable. Reopen the archive.".into())
}
fn location(path: &Path) -> Result<Location, String> {
    match paths::locate(path)? {
        Some(location) => Ok(location),
        None => Ok(Location {
            source: Source::new(path)?,
            node: 0,
        }),
    }
}
pub(crate) fn page(
    path: &Path,
    offset: usize,
    limit: usize,
) -> Result<FileViewEntriesPage, String> {
    let location = location(path)?;
    let id = location.node;
    request(
        location,
        |reply| Operation::Page(id, offset, limit, reply),
        None,
        None,
    )
}
#[tauri::command]
pub async fn zip_directory_page(
    path: String,
    offset: usize,
    limit: Option<usize>,
) -> Result<FileViewEntriesPage, String> {
    tokio::task::spawn_blocking(move || page(Path::new(&path), offset, limit.unwrap_or(1000)))
        .await
        .map_err(|e| e.to_string())?
}
pub(crate) fn describe(path: &Path) -> Result<Option<DirectoryEntry>, String> {
    let Some(location) = paths::locate(path)? else {
        return Ok(None);
    };
    let id = location.node;
    request(location, |reply| Operation::Describe(id, reply), None, None).map(Some)
}
pub(crate) fn prefix(path: &Path, count: usize) -> Result<Option<Vec<u8>>, String> {
    let Some(location) = paths::locate(path)? else {
        return Ok(None);
    };
    let id = location.node;
    request(
        location,
        |reply| Operation::Prefix(id, count.min(16 * 1024 * 1024), reply),
        None,
        None,
    )
    .map(Some)
}
pub(crate) fn ensure_local(
    path: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Option<PathBuf>, String> {
    let Some(location) = paths::locate(path)? else {
        return Ok(None);
    };
    let id = location.node;
    let stop = Arc::new(AtomicBool::new(false));
    request(
        location,
        |reply| Operation::Extract(id, stop.clone(), reply),
        Some(cancelled),
        Some(&stop),
    )
    .map(Some)
}

/// Flat keyset pages from the same persistent ZIP namespace used by the file tree.
pub(crate) fn inventory(path: &Path, after: i64) -> Result<Vec<crate::DirectoryEntry>, String> {
    let loc = location(path)?;
    request(loc, |reply| Operation::Inventory(after, reply), None, None)
}

pub(crate) fn companions(path: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let Some(loc) = paths::locate(path)? else {
        return Ok(vec![]);
    };
    let node = loc.node;
    let entries = request(loc, |reply| Operation::Companions(node, reply), None, None)?;
    let mut result = vec![];
    for entry in entries {
        if entry.size.unwrap_or(0) > 64 * 1024 * 1024 {
            return Err("SQLite companion exceeds the 64 MiB inspection limit".into());
        }
        let suffix = if entry.name.ends_with("-wal") {
            "-wal"
        } else if entry.name.ends_with("-shm") {
            "-shm"
        } else {
            "-journal"
        };
        if let Some(path) = ensure_local(Path::new(&entry.path), &|| false)? {
            result.push((suffix.to_string(), path));
        }
    }
    Ok(result)
}
