//! Case-local image vector IPC. Classification writes features in its own worker;
//! this worker handles text queries and explicitly requested incremental backfills.
use crate::scripting::{models, process::ManagedChild, runtime};
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

pub(crate) const MODELS: [&str; 2] = ["openclip-vit-b-32", "openclip-vit-l-14"];
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static RUN: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
static STATUS: Mutex<Option<Value>> = Mutex::new(None);

pub(crate) fn dependencies() -> Vec<String> {
    [
        "torch==2.7.1",
        "torchvision==0.22.1",
        "open_clip_torch==3.3.0",
        "numpy==2.2.6",
        "Pillow==12.3.0",
        "pillow-heif==1.4.0",
        "lancedb==0.41.0",
        "pyarrow==26.0.1",
    ]
    .map(str::to_owned)
    .into()
}
pub(super) fn initialize(root: PathBuf) {
    let _ = ROOT.set(root);
}
pub(crate) fn index_root(database: &Path) -> PathBuf {
    super::engine_root(database).join("vectors-clip-v1")
}
pub(super) fn restore(database: Option<&str>) {
    EPOCH.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut worker) = WORKER.try_lock() {
        *worker = None;
    }
    if let Ok(mut state) = STATUS.lock() {
        *state = database.and_then(|database| {
            let mut saved: Value = serde_json::from_slice(
                &std::fs::read(index_root(Path::new(database)).join("status.json")).ok()?,
            )
            .ok()?;
            saved["database"] = json!(database);
            saved["running"] = json!(false);
            Some(saved)
        });
    }
}
fn status(database: &str, message: &str, processed: u64, total: u64, running: bool) {
    let value = json!({"database":database,"message":message,"processed":processed,"total":total,"running":running});
    if let Ok(mut state) = STATUS.lock() {
        *state = Some(value.clone());
    }
    if !running {
        let root = index_root(Path::new(database));
        if root.is_dir() {
            let _ = std::fs::write(root.join("status.json"), value.to_string());
        }
    }
}
#[tauri::command]
pub fn image_vector_status() -> Value {
    STATUS.lock().ok().and_then(|v| v.clone()).unwrap_or(json!({"message":"CLIP classification also stores image vectors. Index existing images to backfill older galleries."}))
}

struct Worker {
    database: String,
    _child: ManagedChild,
    input: ChildStdin,
    output: mpsc::Receiver<Result<Value, String>>,
}
impl Worker {
    fn start(database: &str, cancelled: &dyn Fn() -> bool) -> Result<Self, String> {
        let root = ROOT.get().ok_or("Image vector runtime unavailable")?;
        let python = runtime::prepare_with_cancellation(
            root,
            "openclip-accelerated-v2",
            runtime::DEFAULT_PYTHON,
            &dependencies(),
            cancelled,
        )?;
        let mut command = Command::new(python.executable);
        runtime::configure_worker(&mut command);
        command
            .args([
                "-I",
                "-B",
                "-u",
                "-c",
                include_str!("../scripting/worker/image_vectors.py"),
            ])
            .arg(index_root(Path::new(database)))
            .arg(root.join("models"))
            .env("HF_HUB_OFFLINE", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env(
                "CULTIVATOR_REQUIRE_CUDA",
                if runtime::nvidia_available() {
                    "1"
                } else {
                    "0"
                },
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = ManagedChild(command.spawn().map_err(|e| e.to_string())?);
        let input = child.stdin.take().ok_or("CLIP input unavailable")?;
        let output = child.stdout.take().ok_or("CLIP output unavailable")?;
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let value = line
                    .map_err(|e| e.to_string())
                    .and_then(|v| serde_json::from_str(&v).map_err(|e| e.to_string()));
                if tx.send(value).is_err() {
                    break;
                }
            }
        });
        let worker = Self {
            database: database.into(),
            _child: child,
            input,
            output: rx,
        };
        worker.receive(cancelled)?;
        Ok(worker)
    }
    fn receive(&self, cancelled: &dyn Fn() -> bool) -> Result<Value, String> {
        let started = Instant::now();
        loop {
            if cancelled() {
                return Err("Image vector operation cancelled".into());
            }
            match self.output.recv_timeout(Duration::from_millis(100)) {
                Ok(value) => {
                    let value = value?;
                    if let Some(error) = value["error"].as_str() {
                        return Err(error.into());
                    }
                    return Ok(value);
                }
                Err(mpsc::RecvTimeoutError::Timeout)
                    if started.elapsed() < Duration::from_secs(600) => {}
                Err(error) => return Err(format!("CLIP worker unavailable: {error}")),
            }
        }
    }
}
fn call(database: &str, request: Value, cancelled: &dyn Fn() -> bool) -> Result<Value, String> {
    let canonical = Path::new(database)
        .canonicalize()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let mut slot = loop {
        if cancelled() {
            return Err("Image vector operation cancelled".into());
        }
        match WORKER.try_lock() {
            Ok(slot) => break slot,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            Err(_) => return Err("CLIP worker lock unavailable".into()),
        }
    };
    if slot.as_ref().is_none_or(|w| w.database != canonical) {
        *slot = Some(Worker::start(&canonical, cancelled)?);
    }
    let worker = slot.as_mut().ok_or("CLIP worker unavailable")?;
    let response = writeln!(worker.input, "{request}")
        .and_then(|_| worker.input.flush())
        .map_err(|e| e.to_string())
        .and_then(|_| worker.receive(cancelled));
    if response.is_err() {
        *slot = None;
    }
    response
}

pub(crate) async fn search(
    database: &str,
    query: &str,
    cancelled: Arc<AtomicBool>,
) -> Result<(Vec<Value>, Vec<String>), String> {
    let root = index_root(Path::new(database));
    if !root.is_dir() {
        return Ok((vec![], vec![]));
    }
    let pool = crate::plugins::open_case_database(database).await?;
    let exists: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name='media_gallery_items'")
            .fetch_one(&pool)
            .await
            .map_err(|e| e.to_string())?;
    if exists == 0 {
        return Ok((vec![], vec![]));
    }
    let jobs: Vec<String> = sqlx::query_scalar("SELECT DISTINCT g.job_id FROM media_gallery_items g JOIN plugin_jobs j ON j.id=g.job_id WHERE g.media_type='image' AND j.status='complete'")
        .fetch_all(&pool).await.map_err(|e| e.to_string())?;
    pool.close().await;
    if jobs.is_empty() {
        return Ok((vec![], vec![]));
    }
    let database = database.to_owned();
    let query = query.chars().take(512).collect::<String>();
    let epoch = EPOCH.load(Ordering::Relaxed);
    tokio::task::spawn_blocking(move || {
        let stop = || cancelled.load(Ordering::Relaxed) || EPOCH.load(Ordering::Relaxed) != epoch;
        let runtime = ROOT.get().ok_or("Image runtime unavailable")?;
        let mut hits = vec![];
        let mut warnings = vec![];
        for model in MODELS {
            let table = model.replace('-', "_") + "_images_v1.lance";
            if !root.join("lance").join(table).is_dir() {
                continue;
            }
            if let Err(error) = models::require(&runtime.join("models"), model) {
                warnings.push(error);
                continue;
            }
            match call(
                &database,
                json!({"op":"search","model":model,"query":query,"jobs":jobs,"limit":32}),
                &stop,
            ) {
                Ok(value) => hits.extend(value["hits"].as_array().cloned().unwrap_or_default()),
                Err(error) => warnings.push(format!("CLIP image retrieval unavailable: {error}")),
            }
        }
        Ok((hits, warnings))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn index_case_images(database: String, model: String) -> Result<(), String> {
    if super::case_indexer_status().database.as_deref() != Some(&database) {
        return Err("Image indexing is restricted to the active case".into());
    }
    if !MODELS.contains(&model.as_str()) {
        return Err("Invalid CLIP model".into());
    }
    let root = ROOT.get().ok_or("Image runtime unavailable")?;
    models::require(&root.join("models"), &model)?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut run = RUN.lock().map_err(|e| e.to_string())?;
        if run.is_some() {
            return Err("Image indexing is already running".into());
        }
        *run = Some(stop.clone());
    }
    let epoch = EPOCH.load(Ordering::Relaxed);
    status(
        &database,
        "Preparing incremental CLIP image indexing",
        0,
        0,
        true,
    );
    tauri::async_runtime::spawn(async move {
        let result = backfill(&database, &model, stop, epoch).await;
        if EPOCH.load(Ordering::Relaxed) == epoch {
            if let Err(error) = result {
                if let Ok(mut worker) = WORKER.try_lock() {
                    *worker = None;
                }
                status(&database, &error, 0, 0, false);
            }
        }
        if let Ok(mut run) = RUN.lock() {
            *run = None;
        }
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_image_index() {
    if let Ok(run) = RUN.lock() {
        if let Some(stop) = &*run {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

async fn backfill(
    database: &str,
    model: &str,
    stop: Arc<AtomicBool>,
    epoch: u64,
) -> Result<(), String> {
    let pool = crate::plugins::open_case_database(database).await?;
    let jobs: Vec<String> = sqlx::query_scalar("SELECT DISTINCT g.job_id FROM media_gallery_items g JOIN plugin_jobs j ON j.id=g.job_id WHERE g.media_type='image' AND j.status='complete'")
        .fetch_all(&pool).await.map_err(|e| e.to_string())?;
    let jobs = serde_json::to_string(&jobs).map_err(|e| e.to_string())?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_gallery_items WHERE media_type='image' AND job_id IN (SELECT value FROM json_each(?))")
        .bind(&jobs).fetch_one(&pool).await.map_err(|e| e.to_string())?;
    let mut after = String::new();
    let mut processed = 0u64;
    let mut failed = 0usize;
    loop {
        if stop.load(Ordering::Relaxed) || EPOCH.load(Ordering::Relaxed) != epoch {
            return Err("Image indexing stopped".into());
        }
        let rows = sqlx::query("SELECT id,datasource_id,job_id,path,name,payload FROM media_gallery_items WHERE media_type='image' AND id>? AND job_id IN (SELECT value FROM json_each(?)) ORDER BY id LIMIT 64")
            .bind(&after).bind(&jobs).fetch_all(&pool).await.map_err(|e| e.to_string())?;
        if rows.is_empty() {
            break;
        }
        let mut records = vec![];
        for row in &rows {
            let payload: Value =
                serde_json::from_str(row.get::<&str, _>("payload")).map_err(|e| e.to_string())?;
            records.push(json!({"datasourceId":row.get::<String,_>("datasource_id"),"jobId":row.get::<String,_>("job_id"),"path":row.get::<String,_>("path"),"name":row.get::<String,_>("name"),"mediaPath":payload["mediaPath"],"size":payload["size"],"modifiedMs":payload["modifiedMs"]}));
            after = row.get("id");
        }
        let db = database.to_owned();
        let model_id = model.to_owned();
        let flag = stop.clone();
        let missing = tokio::task::spawn_blocking(move || {
            call(
                &db,
                json!({"op":"missing","model":model_id,"records":records}),
                &|| flag.load(Ordering::Relaxed) || EPOCH.load(Ordering::Relaxed) != epoch,
            )
        })
        .await
        .map_err(|e| e.to_string())??;
        for batch in missing["records"]
            .as_array()
            .ok_or("Invalid image checkpoint response")?
            .chunks(8)
        {
            let records = batch.to_vec();
            let db = database.to_owned();
            let model_id = model.to_owned();
            let flag = stop.clone();
            status(
                database,
                &format!("Embedding images with CLIP; {failed} failures"),
                processed,
                total as u64,
                true,
            );
            let response = tokio::task::spawn_blocking(move || {
                let cancelled =
                    || flag.load(Ordering::Relaxed) || EPOCH.load(Ordering::Relaxed) != epoch;
                let mut ready = vec![];
                let mut unreadable = 0;
                for mut record in records {
                    match crate::evidence::ensure_local_checked(
                        Path::new(record["mediaPath"].as_str().ok_or("Missing media path")?),
                        &cancelled,
                    ) {
                        Ok(path) => {
                            record["readPath"] = json!(path);
                            ready.push(record);
                        }
                        Err(_) if !cancelled() => unreadable += 1,
                        Err(error) => return Err(error),
                    }
                }
                let value = call(
                    &db,
                    json!({"op":"index","model":model_id,"records":ready}),
                    &cancelled,
                )?;
                Ok::<_, String>((value, unreadable))
            })
            .await
            .map_err(|e| e.to_string())??;
            failed += response.1 + response.0["failed"].as_u64().unwrap_or(0) as usize;
        }
        processed += rows.len() as u64;
        status(
            database,
            &format!("CLIP images checked: {processed}/{total}; {failed} failures"),
            processed,
            total as u64,
            true,
        );
    }
    let db = database.to_owned();
    let model_id = model.to_owned();
    let flag = stop.clone();
    status(
        database,
        "Compacting image vectors and building the search index",
        processed,
        total as u64,
        true,
    );
    tokio::task::spawn_blocking(move || {
        call(&db, json!({"op":"finish","model":model_id}), &|| {
            flag.load(Ordering::Relaxed) || EPOCH.load(Ordering::Relaxed) != epoch
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    pool.close().await;
    if processed != total as u64 {
        return Err("Case media changed during indexing; index images again to reconcile".into());
    }
    status(
        database,
        &format!("CLIP image vectors ready: {processed} images checked; {failed} failures"),
        processed,
        total as u64,
        false,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires downloaded CLIP models and CULTIVATOR_IMAGE_FIXTURE gallery rows"]
    async fn backfills_existing_images_and_reuses_them_after_reopening() {
        initialize(PathBuf::from(
            std::env::var("CULTIVATOR_IMAGE_PYTHON_ROOT").unwrap(),
        ));
        let fixtures: Vec<Value> = serde_json::from_slice(
            &std::fs::read(std::env::var("CULTIVATOR_IMAGE_FIXTURE").unwrap()).unwrap(),
        )
        .unwrap();
        assert!(!fixtures.is_empty());
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("case.sqlite");
        let pool = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&database)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::raw_sql("CREATE TABLE plugin_jobs(id TEXT PRIMARY KEY,status TEXT); CREATE TABLE media_gallery_items(id TEXT PRIMARY KEY,datasource_id TEXT,job_id TEXT,path TEXT,name TEXT,media_type TEXT,payload TEXT);").execute(&pool).await.unwrap();
        for row in &fixtures {
            sqlx::query("INSERT OR IGNORE INTO plugin_jobs VALUES(?,'complete')")
                .bind(row["job_id"].as_str())
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO media_gallery_items VALUES(?,?,?,?,?,'image',?)")
                .bind(row["id"].as_str())
                .bind(row["datasource_id"].as_str())
                .bind(row["job_id"].as_str())
                .bind(row["path"].as_str())
                .bind(row["name"].as_str())
                .bind(row["payload"].as_str())
                .execute(&pool)
                .await
                .unwrap();
        }
        pool.close().await;
        let database = database.to_str().unwrap();
        let epoch = EPOCH.load(Ordering::Relaxed);
        backfill(database, MODELS[0], Arc::new(AtomicBool::new(false)), epoch)
            .await
            .unwrap();
        assert_eq!(image_vector_status()["processed"], fixtures.len());
        assert!(image_vector_status()["message"]
            .as_str()
            .unwrap()
            .ends_with("0 failures"));
        *WORKER.lock().unwrap() = None;
        let (hits, warnings) = search(database, "a photograph", Arc::new(AtomicBool::new(false)))
            .await
            .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(hits.len(), fixtures.len());
        for hit in hits {
            assert_eq!(hit["kind"], "image");
            assert!(fixtures
                .iter()
                .any(|row| row["path"] == hit["imagePath"] && row["job_id"] == hit["jobId"]));
        }
        backfill(database, MODELS[0], Arc::new(AtomicBool::new(false)), epoch)
            .await
            .unwrap();
        assert_eq!(image_vector_status()["processed"], fixtures.len());
        *WORKER.lock().unwrap() = None;
    }
}
