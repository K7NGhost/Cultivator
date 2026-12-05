use grep::{
    matcher::Matcher,
    regex::{RegexMatcher, RegexMatcherBuilder},
    searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkFinish, SinkMatch},
};
use ignore::{WalkBuilder, WalkState};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    Row, SqlitePool, TypeInfo, ValueRef,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};
use tauri::{Emitter, Manager};

mod artifact_view;
mod chat;
mod drone;
mod discovery;
mod evidence;
mod file_view_scan;
mod indexing;
mod jobs;
mod mapping;
mod mcp;
mod plugins;
pub mod preview;
mod reports;
mod scripting;
#[path = "tauri/commands.rs"]
mod tauri_commands;
pub mod thumbnails;
mod zip_browser;

const MAX_TREE_DEPTH: usize = 12;
const MAX_DIRECTORY_CHILDREN: usize = 500;
const MAX_LIST_ENTRIES: usize = 1_000;
const MAX_FILE_VIEW_ENTRIES: usize = 10_000;
const SEARCH_BATCH_FILE_LIMIT: u64 = 64;
const SEARCH_BATCH_MATCH_LIMIT: usize = 2_048;
const SEARCH_BATCH_INTERVAL: Duration = Duration::from_millis(100);
const SEARCH_PROGRESS_EVENT: &str = "search-progress";
const SEARCH_SUMMARIES_EVENT: &str = "search-summaries";
const SEARCH_WORKER_FLAG: &str = "--cultivator-search-worker";
const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "psd", "nef", "tiff", "bmp", "tcc", "tif", "webp", "heic", "heif",
    "hif", "avif",
];
const VIDEO_EXTENSIONS: &[&str] = &[
    "asf", "mov", "m1v", "m2v", "m4v", "mp4", "mpeg", "mpg", "mpe", "rm", "wmv", "mpv", "flv",
    "swf",
];
const AUDIO_EXTENSIONS: &[&str] = &[
    "aiff", "aif", "flac", "wav", "caf", "m4a", "ape", "wma", "mp2", "mp1", "mp3", "aac", "mp4", "m4p",
    "m1a", "m2a", "m4r", "mpa", "m3u", "mid", "midi", "ogg",
];
const ARCHIVE_EXTENSIONS: &[&str] = &[
    "zip", "rar", "7zip", "7z", "arj", "tar", "gzip", "bzip", "bzip2", "cab", "jar", "cpio", "ar",
    "gz", "tgz", "bz2",
];
const DATABASE_EXTENSIONS: &[&str] = &["db", "db3", "sqlite", "sqlite3"];
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "htm", "html", "doc", "docx", "odt", "xls", "xlsx", "ppt", "pptx", "pdf", "txt", "rtf",
];
const EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe", "msi", "cmd", "com", "bat", "reg", "scr", "dll", "ini",
];
const ALL_FILE_VIEW_IDS: &[&str] = &[
    "file-types:extension:images",
    "file-types:extension:videos",
    "file-types:extension:audio",
    "file-types:extension:archives",
    "file-types:extension:databases",
    "file-types:extension:documents",
    "file-types:extension:documents:html",
    "file-types:extension:documents:office",
    "file-types:extension:documents:pdf",
    "file-types:extension:documents:text",
    "file-types:extension:documents:rtf",
    "file-types:extension:executables",
    "file-types:extension:executables:exe",
    "file-types:extension:executables:msi",
    "file-types:extension:executables:dll",
    "file-types:extension:executables:bat",
    "file-types:extension:executables:cmd",
    "file-types:extension:executables:com",
    "file-types:extension:executables:reg",
    "file-types:extension:executables:scr",
    "file-types:extension:executables:ini",
    "file-types:mime:image",
    "file-types:mime:image:jpeg",
    "file-types:mime:image:png",
    "file-types:mime:image:gif",
    "file-types:mime:image:webp",
    "file-types:mime:video",
    "file-types:mime:video:mp4",
    "file-types:mime:audio",
    "file-types:mime:audio:mpeg",
    "file-types:mime:text",
    "file-types:mime:text:plain",
    "file-types:mime:text:html",
    "file-types:mime:application",
    "file-types:mime:application:pdf",
    "file-types:mime:application:zip",
    "deleted:file-system",
    "deleted:all",
    "file-size:50-200mb",
    "file-size:200mb-1gb",
    "file-size:1gb-plus",
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryTreeNode {
    id: String,
    name: String,
    path: String,
    kind: EntryKind,
    files: usize,
    children: Option<Vec<DirectoryTreeNode>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    display_path: Option<String>,
    id: String,
    name: String,
    path: String,
    kind: EntryKind,
    size: Option<u64>,
    modified_ms: Option<u128>,
    child_count: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DirectoryListing {
    root_path: String,
    root_name: String,
    tree: DirectoryTreeNode,
    entries: Vec<DirectoryEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileViewIndex {
    entries: HashMap<String, Vec<DirectoryEntry>>,
    counts: HashMap<String, usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileViewEntriesPage {
    entries: Vec<DirectoryEntry>,
    total_count: usize,
    offset: usize,
    limit: usize,
    has_next_page: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CaseWorkspacePaths {
    folder_path: String,
    database_path: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchMatch {
    id: String,
    file: String,
    path: String,
    line: u64,
    column: u64,
    kind: String,
    matched_text: String,
    context: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResult {
    matches: Vec<SearchMatch>,
    elapsed_ms: u128,
    cancelled: bool,
    scanned_files: u64,
    total_files: u64,
    total_complete: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchProgress {
    search_id: String,
    scanned_files: u64,
    total_files: u64,
    total_complete: bool,
    elapsed_ms: u128,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchFileSummary {
    path: String,
    file: String,
    kind: String,
    match_count: u64,
    matched_lines: Vec<u64>,
    first_match: SearchMatch,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchSummaries {
    search_id: String,
    files: Vec<SearchFileSummary>,
    elapsed_ms: u128,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SqliteTableSummary {
    name: String,
    table_type: String,
    row_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SqliteTableRows {
    columns: Vec<String>,
    rows: Vec<Vec<JsonValue>>,
    total_rows: i64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchRequest {
    search_id: String,
    root_path: String,
    query: String,
    regex: bool,
    case_sensitive: bool,
    binary_files: bool,
}

#[derive(Clone, Default)]
struct SearchRegistry {
    active: Arc<Mutex<Option<ActiveSearch>>>,
    pending_cancellations: Arc<Mutex<HashSet<String>>>,
}

#[derive(Clone)]
struct ActiveSearch {
    search_id: String,
    cancelled: Arc<AtomicBool>,
    child: Option<Arc<Mutex<Child>>>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "camelCase")]
enum SearchWorkerOutput {
    Progress(SearchProgress),
    Summaries(SearchSummaries),
    Done(SearchResult),
    Error(String),
}

#[derive(Default)]
struct GrepSearchBatch {
    scanned_files: u64,
    total_files: u64,
}

enum GrepSearchMessage {
    Batch(GrepSearchBatch),
}

struct BatchedGrepSender {
    sender: mpsc::Sender<GrepSearchMessage>,
    batch: GrepSearchBatch,
    last_flush: Instant,
}

impl BatchedGrepSender {
    fn new(sender: mpsc::Sender<GrepSearchMessage>) -> Self {
        Self {
            sender,
            batch: GrepSearchBatch::default(),
            last_flush: Instant::now(),
        }
    }

    fn record_file(&mut self) {
        self.batch.total_files += 1;
        self.batch.scanned_files += 1;

        if self.batch.scanned_files >= SEARCH_BATCH_FILE_LIMIT
            || self.last_flush.elapsed() >= SEARCH_BATCH_INTERVAL
        {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.batch.scanned_files == 0 && self.batch.total_files == 0 {
            return;
        }

        let batch = std::mem::take(&mut self.batch);
        let _ = self.sender.send(GrepSearchMessage::Batch(batch));
        self.last_flush = Instant::now();
    }
}

impl Drop for BatchedGrepSender {
    fn drop(&mut self) {
        self.flush();
    }
}

#[derive(Clone)]
enum SearchEventSink {
    Stdout(Arc<Mutex<io::Stdout>>),
}

impl SearchEventSink {
    fn emit_progress(
        &self,
        search_id: &str,
        scanned_files: u64,
        total_files: u64,
        total_complete: bool,
        elapsed_ms: u128,
    ) {
        let progress = SearchProgress {
            search_id: search_id.to_string(),
            scanned_files,
            total_files,
            total_complete,
            elapsed_ms,
        };

        match self {
            SearchEventSink::Stdout(stdout) => {
                emit_worker_output(stdout, &SearchWorkerOutput::Progress(progress));
            }
        }
    }

    fn emit_summaries(&self, search_id: &str, files: Vec<SearchFileSummary>, elapsed_ms: u128) {
        if files.is_empty() {
            return;
        }

        let summaries = SearchSummaries {
            search_id: search_id.to_string(),
            files,
            elapsed_ms,
        };

        match self {
            SearchEventSink::Stdout(stdout) => {
                emit_worker_output(stdout, &SearchWorkerOutput::Summaries(summaries));
            }
        }
    }
}

struct SearchFileSummaryAccumulator {
    path: String,
    file: String,
    kind: String,
    match_count: u64,
    matched_lines: HashSet<u64>,
    first_match: SearchMatch,
}

struct BatchedSearchSummaryEmitter {
    event_sink: SearchEventSink,
    search_id: String,
    started_at: Instant,
    files: HashMap<String, SearchFileSummaryAccumulator>,
    match_count: usize,
    last_flush: Instant,
}

impl BatchedSearchSummaryEmitter {
    fn new(event_sink: SearchEventSink, search_id: String, started_at: Instant) -> Self {
        let now = Instant::now();

        Self {
            event_sink,
            search_id,
            started_at,
            files: HashMap::new(),
            match_count: 0,
            last_flush: now.checked_sub(SEARCH_BATCH_INTERVAL).unwrap_or(now),
        }
    }

    fn record_match(&mut self, search_match: SearchMatch) {
        self.match_count += 1;
        let file_summary = self
            .files
            .entry(search_match.path.clone())
            .or_insert_with(|| SearchFileSummaryAccumulator {
                path: search_match.path.clone(),
                file: search_match.file.clone(),
                kind: search_match.kind.clone(),
                match_count: 0,
                matched_lines: HashSet::new(),
                first_match: search_match.clone(),
            });

        file_summary.match_count += 1;
        file_summary.matched_lines.insert(search_match.line);

        if self.match_count >= SEARCH_BATCH_MATCH_LIMIT
            || self.last_flush.elapsed() >= SEARCH_BATCH_INTERVAL
        {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.files.is_empty() {
            return;
        }

        let files = std::mem::take(&mut self.files)
            .into_values()
            .map(|summary| {
                let mut matched_lines = summary.matched_lines.into_iter().collect::<Vec<_>>();
                matched_lines.sort_unstable();

                SearchFileSummary {
                    path: summary.path,
                    file: summary.file,
                    kind: summary.kind,
                    match_count: summary.match_count,
                    matched_lines,
                    first_match: summary.first_match,
                }
            })
            .collect::<Vec<_>>();

        self.event_sink.emit_summaries(
            &self.search_id,
            files,
            self.started_at.elapsed().as_millis(),
        );
        self.match_count = 0;
        self.last_flush = Instant::now();
    }
}

impl Drop for BatchedSearchSummaryEmitter {
    fn drop(&mut self) {
        self.flush();
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "lowercase")]
enum EntryKind {
    Directory,
    File,
}

#[tauri::command]
async fn list_directory(path: String) -> Result<DirectoryListing, String> {
    tokio::task::spawn_blocking(move || list_directory_impl(path))
        .await
        .map_err(|error| format!("Failed to join directory scan task: {error}"))?
}

fn list_directory_impl(path: String) -> Result<DirectoryListing, String> {
    let root = PathBuf::from(path);

    if !root.is_dir() && evidence::indexed_metadata(&root)?.is_none() {
        return Err("Selected path is not a directory.".to_string());
    }

    let root_name = display_name(&root);
    let tree = build_tree_node(&root, 0)?;
    let entries = list_immediate_entries(&root)?;

    Ok(DirectoryListing {
        root_path: root.to_string_lossy().to_string(),
        root_name,
        tree,
        entries,
    })
}

#[tauri::command]
async fn list_directory_entries(path: String) -> Result<Vec<DirectoryEntry>, String> {
    tokio::task::spawn_blocking(move || list_directory_entries_impl(path))
        .await
        .map_err(|error| format!("Failed to join directory listing task: {error}"))?
}

fn list_directory_entries_impl(path: String) -> Result<Vec<DirectoryEntry>, String> {
    let directory = PathBuf::from(path);
    if zip_browser::is_zip(&directory) || zip_browser::is_virtual(&directory) {
        return Ok(zip_browser::page(&directory, 0, MAX_LIST_ENTRIES)?.entries);
    }

    if !directory.is_dir() && evidence::indexed_metadata(&directory)?.is_none() {
        return Err("Selected tree item is not a directory.".to_string());
    }

    list_immediate_entries(&directory)
}

#[tauri::command]
async fn describe_paths(paths: Vec<String>) -> Result<Vec<DirectoryEntry>, String> {
    tokio::task::spawn_blocking(move || describe_paths_impl(paths))
        .await
        .map_err(|error| format!("Failed to join path description task: {error}"))?
}

fn describe_paths_impl(paths: Vec<String>) -> Result<Vec<DirectoryEntry>, String> {
    let mut entries = Vec::new();

    for path in paths {
        let path = PathBuf::from(path);

        if !path.exists() && !zip_browser::is_virtual(&path) && evidence::indexed_metadata(&path)?.is_none() {
            continue;
        }

        entries.push(build_directory_entry(&path)?);
    }

    Ok(entries)
}

#[tauri::command]
async fn list_file_view_entries_page(
    roots: Vec<String>,
    view_id: String,
    offset: usize,
    limit: Option<usize>,
) -> Result<FileViewEntriesPage, String> {
    tokio::task::spawn_blocking(move || {
        list_file_view_entries_page_impl(roots, &view_id, offset, limit)
    })
    .await
    .map_err(|error| format!("Failed to join file view page scan task: {error}"))?
}

#[tauri::command]
async fn build_file_view_index(
    roots: Vec<String>,
    request_id: Option<String>,
) -> Result<FileViewIndex, String> {
    let scan = file_view_scan::Scan::start(request_id)?;
    tokio::task::spawn_blocking(move || {
        build_file_view_index_with_cancellation(roots, &|| scan.cancelled())
    })
    .await
    .map_err(|error| format!("Failed to join file view index task: {error}"))?
}

#[tauri::command]
fn python_runtime_status(
    app_handle: tauri::AppHandle,
) -> Result<scripting::runtime::RuntimeStatus, String> {
    plugins::python_runtime_status(app_handle)
}

#[tauri::command]
async fn prepare_python_runtime(
    app_handle: tauri::AppHandle,
) -> Result<scripting::runtime::RuntimeStatus, String> {
    plugins::prepare_python_runtime(app_handle).await
}

#[tauri::command]
async fn plugin_model_settings(
    app_handle: tauri::AppHandle,
) -> Result<scripting::models::ModelSettings, String> {
    let root = plugins::python_runtime_directory(&app_handle)?.join("models");
    tauri::async_runtime::spawn_blocking(move || scripting::models::status(&root))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn download_plugin_model(app_handle: tauri::AppHandle, model_id: String) -> Result<(), String> {
    scripting::models::start(plugins::python_runtime_directory(&app_handle)?, model_id)
}

#[tauri::command]
fn cancel_plugin_model_download() -> Result<(), String> {
    scripting::models::cancel()
}

#[tauri::command]
fn list_python_plugins(
    app_handle: tauri::AppHandle,
) -> Result<Vec<plugins::PythonPluginManifest>, String> {
    plugins::list_python_plugins(app_handle)
}

#[tauri::command]
fn list_python_plugin_folders(app_handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    plugins::list_python_plugin_folders(app_handle)
}

#[tauri::command]
fn open_python_plugin_directory(app_handle: tauri::AppHandle) -> Result<(), String> {
    plugins::open_python_plugin_directory(app_handle)
}

#[tauri::command]
fn open_python_plugin_directory_in_vscode(app_handle: tauri::AppHandle) -> Result<(), String> {
    plugins::open_python_plugin_directory_in_vscode(app_handle)
}

#[tauri::command]
fn open_python_api_guide(app_handle: tauri::AppHandle) -> Result<(), String> {
    plugins::open_python_api_guide(app_handle)
}

#[tauri::command]
fn create_python_plugin(
    app_handle: tauri::AppHandle,
    request: plugins::CreatePythonPluginRequest,
) -> Result<plugins::CreatedPythonPlugin, String> {
    plugins::create_python_plugin(app_handle, request)
}

#[tauri::command]
fn create_python_plugin_folder(
    app_handle: tauri::AppHandle,
    request: plugins::CreatePythonPluginFolderRequest,
) -> Result<String, String> {
    plugins::create_python_plugin_folder(app_handle, request)
}

#[tauri::command]
fn delete_python_plugin(
    app_handle: tauri::AppHandle,
    request: plugins::DeletePythonPluginRequest,
) -> Result<(), String> {
    plugins::delete_python_plugin(app_handle, request)
}

#[tauri::command]
fn move_python_plugin(
    app_handle: tauri::AppHandle,
    request: plugins::MovePythonPluginRequest,
) -> Result<String, String> {
    plugins::move_python_plugin(app_handle, request)
}

#[tauri::command]
async fn export_python_plugins(
    app_handle: tauri::AppHandle,
    request: plugins::ExportPythonPluginsRequest,
) -> Result<plugins::PluginBundleExportResult, String> {
    tokio::task::spawn_blocking(move || plugins::export_python_plugins(app_handle, request))
        .await
        .map_err(|error| format!("Failed to join plugin export task: {error}"))?
}

#[tauri::command]
async fn import_python_plugins(
    app_handle: tauri::AppHandle,
    request: plugins::ImportPythonPluginsRequest,
) -> Result<plugins::PluginBundleImportResult, String> {
    tokio::task::spawn_blocking(move || plugins::import_python_plugins(app_handle, request))
        .await
        .map_err(|error| format!("Failed to join plugin import task: {error}"))?
}

#[tauri::command]
async fn list_plugin_jobs(
    case_database_path: String,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<Vec<plugins::PluginJobRecord>, String> {
    plugins::list_plugin_jobs(case_database_path, limit, offset).await
}

#[tauri::command]
async fn list_plugin_logs(
    case_database_path: String,
    limit: Option<i64>,
) -> Result<Vec<plugins::PluginLogRecord>, String> {
    plugins::list_plugin_logs(case_database_path, limit).await
}

#[tauri::command]
async fn list_plugin_artifacts(
    case_database_path: String,
) -> Result<Vec<plugins::PluginArtifactRecord>, String> {
    plugins::list_plugin_artifacts(case_database_path).await
}

#[tauri::command]
async fn delete_plugin_artifact(
    case_database_path: String,
    artifact_id: String,
) -> Result<(), String> {
    plugins::delete_plugin_artifact(case_database_path, artifact_id).await
}

#[tauri::command]
async fn delete_plugin_artifacts(
    case_database_path: String,
    artifact_ids: Vec<String>,
) -> Result<(), String> {
    plugins::delete_plugin_artifacts(case_database_path, artifact_ids).await
}

#[tauri::command]
async fn list_media_gallery(
    case_database_path: String,
    datasource_id: Option<String>,
) -> Result<plugins::MediaGallery, String> {
    plugins::list_media_gallery(case_database_path, datasource_id).await
}

#[tauri::command]
async fn list_media_gallery_page(
    case_database_path: String,
    datasource_id: String,
    media_type: String,
    offset: u32,
    limit: u32,
    categories: Option<Vec<i64>>,
    directory: Option<String>,
    visual_options: Option<plugins::MediaVisualOptions>,
) -> Result<plugins::MediaGalleryPage, String> {
    plugins::list_media_gallery_page(
        case_database_path,
        datasource_id,
        media_type,
        offset,
        limit,
        categories,
        directory,
        visual_options,
    )
    .await
}

#[tauri::command]
async fn set_media_classification(
    case_database_path: String,
    source_path: String,
    category: Option<i64>,
) -> Result<(), String> {
    plugins::set_media_classification(case_database_path, source_path, category).await
}

#[tauri::command]
async fn list_custom_classifications(
    case_database_path: String,
) -> Result<Vec<plugins::CustomClassification>, String> {
    plugins::list_custom_classifications(case_database_path).await
}

#[tauri::command]
async fn save_custom_classification(
    case_database_path: String,
    category: Option<i64>,
    name: String,
    color: String,
) -> Result<plugins::CustomClassification, String> {
    plugins::save_custom_classification(case_database_path, category, name, color).await
}

#[tauri::command]
async fn delete_custom_classification(
    case_database_path: String,
    category: i64,
) -> Result<(), String> {
    plugins::delete_custom_classification(case_database_path, category).await
}

#[tauri::command]
async fn list_file_view_media_page(
    case_database_path: String,
    roots: Vec<String>,
    media_type: String,
    categories: Vec<i64>,
    offset: u32,
    limit: u32,
    directory: Option<String>,
) -> Result<plugins::MediaGalleryPage, String> {
    plugins::list_file_view_media_page(
        case_database_path,
        roots,
        media_type,
        categories,
        offset,
        limit,
        directory,
    )
    .await
}

#[tauri::command]
async fn list_media_directories(
    case_database_path: String,
    datasource_id: String,
    indexed: bool,
) -> Result<Vec<plugins::MediaDirectory>, String> {
    plugins::list_media_directories(case_database_path, datasource_id, indexed).await
}

#[tauri::command]
async fn load_media_details(
    case_database_path: String,
    datasource_id: String,
    source_path: String,
) -> Result<plugins::MediaItem, String> {
    plugins::load_media_details(case_database_path, datasource_id, source_path).await
}

#[tauri::command]
async fn render_media_thumbnail(
    app_handle: tauri::AppHandle,
    case_database_path: String,
    source_path: String,
    media_id: String,
    request_id: String,
    priority: thumbnails::Priority,
) -> Result<plugins::thumbnail_cache::ThumbnailResponse, String> {
    plugins::render_media_thumbnail(
        app_handle,
        case_database_path,
        source_path,
        media_id,
        request_id,
        priority,
    )
    .await
}

#[tauri::command]
fn update_media_thumbnail(
    app_handle: tauri::AppHandle,
    request_id: String,
    priority: Option<thumbnails::Priority>,
) -> Result<(), String> {
    plugins::update_media_thumbnail(&app_handle, &request_id, priority)
}

#[tauri::command]
fn configure_thumbnail_memory(memory_mb: u64) -> Result<(), String> {
    plugins::configure_thumbnail_memory(memory_mb)
}

#[tauri::command]
async fn remove_datasource(
    app_handle: tauri::AppHandle,
    case_database_path: String,
    case_id: String,
    datasource_id: String,
) -> Result<(), String> {
    use tauri::Manager;
    if app_handle
        .state::<Arc<jobs::JobManager>>()
        .has_active_datasource(&case_database_path, &datasource_id)
    {
        return Err("Cancel or wait for this datasource's plugin jobs before deleting it.".into());
    }
    let canonical = fs::canonicalize(&case_database_path).map_err(|e| e.to_string())?;
    let manager = app_handle.state::<Arc<jobs::JobManager>>();
    let resource = manager.resource(format!(
        "{}:{}",
        canonical.to_string_lossy().to_lowercase(),
        datasource_id
    ));
    let _guard = resource.try_lock().map_err(|_| {
        "This datasource is being processed. Cancel or wait for its jobs before deleting it."
    })?;
    plugins::remove_datasource(case_database_path, case_id, datasource_id).await
}

#[tauri::command]
async fn submit_plugin_run(
    app_handle: tauri::AppHandle,
    request: plugins::SubmitPluginRunRequest,
) -> Result<plugins::SubmittedPluginRun, String> {
    plugins::submit_plugin_run(app_handle, request).await
}

#[tauri::command]
async fn get_plugin_run(
    case_database_path: String,
    run_id: String,
) -> Result<plugins::PluginRunSnapshot, String> {
    plugins::get_plugin_run(case_database_path, run_id).await
}

#[tauri::command]
async fn pause_plugin_run(
    app_handle: tauri::AppHandle,
    run_id: String,
    paused: bool,
) -> Result<bool, String> {
    plugins::pause_plugin_run(app_handle, run_id, paused).await
}

#[tauri::command]
async fn cancel_plugin_job(app_handle: tauri::AppHandle, job_id: String) -> Result<bool, String> {
    plugins::cancel_plugin_job(app_handle, job_id).await
}

#[tauri::command]
async fn pause_plugin_job(
    app_handle: tauri::AppHandle,
    job_id: String,
    paused: bool,
) -> Result<bool, String> {
    plugins::pause_plugin_job(app_handle, job_id, paused).await
}

#[tauri::command]
async fn cancel_plugin_run(app_handle: tauri::AppHandle, run_id: String) -> Result<bool, String> {
    plugins::cancel_plugin_run(app_handle, run_id).await
}

#[tauri::command]
fn create_case_workspace(
    parent_directory: String,
    case_name: String,
) -> Result<CaseWorkspacePaths, String> {
    let parent_path = PathBuf::from(parent_directory);

    if !parent_path.is_dir() {
        return Err("Selected case location is not a directory.".to_string());
    }

    let folder_name = sanitize_case_folder_name(&case_name);

    if folder_name.is_empty() {
        return Err("Case name must contain at least one valid folder character.".to_string());
    }

    let case_path = next_available_case_path(&parent_path, &folder_name);

    fs::create_dir(&case_path).map_err(|error| format!("Failed to create case folder: {error}"))?;

    for folder in ["evidence", "artifacts", "reports", "exports"] {
        fs::create_dir(case_path.join(folder))
            .map_err(|error| format!("Failed to create case subfolder '{folder}': {error}"))?;
    }

    let database_path = case_path.join("case.sqlite");

    Ok(CaseWorkspacePaths {
        folder_path: case_path.to_string_lossy().to_string(),
        database_path: database_path.to_string_lossy().to_string(),
    })
}

#[tauri::command]
async fn search_files(
    app_handle: tauri::AppHandle,
    search_registry: tauri::State<'_, SearchRegistry>,
    request: SearchRequest,
) -> Result<SearchResult, String> {
    let active_search = search_registry.active.clone();
    let pending_cancellations = search_registry.pending_cancellations.clone();

    tauri::async_runtime::spawn_blocking(move || {
        search_files_in_worker_process(app_handle, active_search, pending_cancellations, request)
    })
    .await
    .map_err(|error| format!("Search worker failed: {error}"))?
}

#[tauri::command]
fn cancel_search(
    search_registry: tauri::State<'_, SearchRegistry>,
    search_id: String,
) -> Result<bool, String> {
    let active_search = search_registry
        .active
        .lock()
        .map_err(|_| "Search registry lock is poisoned.".to_string())?
        .clone();

    if let Some(active_search) = active_search {
        if active_search.search_id == search_id {
            active_search.cancelled.store(true, Ordering::SeqCst);

            if let Some(child) = active_search.child {
                let _ = child
                    .lock()
                    .map_err(|_| "Search worker lock is poisoned.".to_string())?
                    .kill();
            }

            return Ok(true);
        }
    }

    search_registry
        .pending_cancellations
        .lock()
        .map_err(|_| "Search registry lock is poisoned.".to_string())?
        .insert(search_id);

    Ok(true)
}

#[tauri::command]
async fn read_search_match_details(
    path: String,
    query: String,
    regex: bool,
    case_sensitive: bool,
    binary_files: bool,
) -> Result<Vec<SearchMatch>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        search_single_file_matches(path, query, regex, case_sensitive, binary_files)
    })
    .await
    .map_err(|error| format!("Search details worker failed: {error}"))?
}

fn search_single_file_matches(
    path: String,
    query: String,
    regex: bool,
    case_sensitive: bool,
    binary_files: bool,
) -> Result<Vec<SearchMatch>, String> {
    let mut matches = Vec::new();
    let path = PathBuf::from(path);
    let trimmed_query = query.trim();

    if !path.is_file() {
        return Err("Search details path is not a file.".to_string());
    }

    if trimmed_query.is_empty() {
        return Ok(matches);
    }

    let matcher = build_grep_matcher(trimmed_query, regex, case_sensitive)
        .map_err(|error| format!("Failed to build grep matcher: {error}"))?;
    let mut searcher = build_grep_searcher(binary_files);
    let mut sink = CollectingGrepSink {
        path: &path,
        matcher: &matcher,
        matches: &mut matches,
    };

    searcher
        .search_path(&matcher, &path, &mut sink)
        .map_err(|error| format!("Failed to search file '{}': {error}", path.display()))?;

    Ok(matches)
}

fn apply_pending_search_cancellation(
    pending_cancellations: &Arc<Mutex<HashSet<String>>>,
    search_id: &str,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    let mut pending_cancellations = pending_cancellations
        .lock()
        .map_err(|_| "Search registry lock is poisoned.".to_string())?;

    if pending_cancellations.remove(search_id) {
        cancelled.store(true, Ordering::SeqCst);
    }

    Ok(())
}

fn clear_search_registration(
    active_search: &Arc<Mutex<Option<ActiveSearch>>>,
    pending_cancellations: &Arc<Mutex<HashSet<String>>>,
    search_id: &str,
) -> Result<(), String> {
    {
        let mut active_search = active_search
            .lock()
            .map_err(|_| "Search registry lock is poisoned.".to_string())?;

        if active_search
            .as_ref()
            .is_some_and(|active_search| active_search.search_id == search_id)
        {
            *active_search = None;
        }
    }

    pending_cancellations
        .lock()
        .map_err(|_| "Search registry lock is poisoned.".to_string())?
        .remove(search_id);

    Ok(())
}

fn search_files_in_worker_process(
    app_handle: tauri::AppHandle,
    active_search: Arc<Mutex<Option<ActiveSearch>>>,
    pending_cancellations: Arc<Mutex<HashSet<String>>>,
    request: SearchRequest,
) -> Result<SearchResult, String> {
    let started_at = Instant::now();
    let search_id = request.search_id.clone();
    let cancelled = Arc::new(AtomicBool::new(false));

    apply_pending_search_cancellation(&pending_cancellations, &search_id, &cancelled)?;
    register_active_search(&active_search, &search_id, cancelled.clone(), None)?;
    apply_pending_search_cancellation(&pending_cancellations, &search_id, &cancelled)?;

    if cancelled.load(Ordering::SeqCst) {
        clear_search_registration(&active_search, &pending_cancellations, &search_id)?;
        return Ok(cancelled_search_result(
            started_at.elapsed().as_millis(),
            0,
            0,
        ));
    }

    let mut child = match spawn_search_worker() {
        Ok(child) => child,
        Err(error) => {
            clear_search_registration(&active_search, &pending_cancellations, &search_id)?;
            return Err(error);
        }
    };
    let mut stdin = match child.stdin.take() {
        Some(stdin) => stdin,
        None => {
            let _ = child.kill();
            clear_search_registration(&active_search, &pending_cancellations, &search_id)?;
            return Err("Search worker stdin was not available.".to_string());
        }
    };
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            let _ = child.kill();
            clear_search_registration(&active_search, &pending_cancellations, &search_id)?;
            return Err("Search worker stdout was not available.".to_string());
        }
    };

    if let Some(stderr) = child.stderr.take() {
        drain_worker_stderr(stderr);
    }

    let child = Arc::new(Mutex::new(child));
    register_active_search(
        &active_search,
        &search_id,
        cancelled.clone(),
        Some(child.clone()),
    )?;

    if cancelled.load(Ordering::SeqCst) {
        let _ = child
            .lock()
            .map_err(|_| "Search worker lock is poisoned.".to_string())?
            .kill();
    } else if let Err(error) = write_worker_request(&mut stdin, &request) {
        let _ = child
            .lock()
            .map_err(|_| "Search worker lock is poisoned.".to_string())?
            .kill();
        clear_search_registration(&active_search, &pending_cancellations, &search_id)?;
        return Err(error);
    }

    drop(stdin);

    let mut final_result = None;
    let mut scanned_files = 0;
    let mut total_files = 0;

    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|error| format!("Failed to read search worker output: {error}"))?;

        if line.trim().is_empty() {
            continue;
        }

        match serde_json::from_str::<SearchWorkerOutput>(&line)
            .map_err(|error| format!("Invalid search worker output: {error}"))?
        {
            SearchWorkerOutput::Progress(progress) => {
                scanned_files = progress.scanned_files;
                total_files = progress.total_files;
                let _ = app_handle.emit(SEARCH_PROGRESS_EVENT, progress);
            }
            SearchWorkerOutput::Summaries(summaries) => {
                let _ = app_handle.emit(SEARCH_SUMMARIES_EVENT, summaries);
            }
            SearchWorkerOutput::Done(result) => {
                final_result = Some(result);
                break;
            }
            SearchWorkerOutput::Error(error) => {
                clear_search_registration(&active_search, &pending_cancellations, &search_id)?;
                let _ = child
                    .lock()
                    .map_err(|_| "Search worker lock is poisoned.".to_string())?
                    .wait();
                return Err(error);
            }
        }
    }

    let status = child
        .lock()
        .map_err(|_| "Search worker lock is poisoned.".to_string())?
        .wait()
        .map_err(|error| format!("Failed to wait for search worker: {error}"))?;
    let was_cancelled = cancelled.load(Ordering::SeqCst);

    clear_search_registration(&active_search, &pending_cancellations, &search_id)?;

    if let Some(result) = final_result {
        return Ok(result);
    }

    if was_cancelled {
        let result =
            cancelled_search_result(started_at.elapsed().as_millis(), scanned_files, total_files);
        emit_search_progress(
            &app_handle,
            &search_id,
            result.scanned_files,
            result.total_files,
            true,
            result.elapsed_ms,
        );
        return Ok(result);
    }

    Err(format!("Search worker exited without a result: {status}"))
}

fn register_active_search(
    active_search: &Arc<Mutex<Option<ActiveSearch>>>,
    search_id: &str,
    cancelled: Arc<AtomicBool>,
    child: Option<Arc<Mutex<Child>>>,
) -> Result<(), String> {
    let mut active_search = active_search
        .lock()
        .map_err(|_| "Search registry lock is poisoned.".to_string())?;

    *active_search = Some(ActiveSearch {
        search_id: search_id.to_string(),
        cancelled,
        child,
    });

    Ok(())
}

fn cancelled_search_result(elapsed_ms: u128, scanned_files: u64, total_files: u64) -> SearchResult {
    SearchResult {
        matches: Vec::new(),
        elapsed_ms,
        cancelled: true,
        scanned_files,
        total_files,
        total_complete: true,
    }
}

fn spawn_search_worker() -> Result<Child, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("Failed to locate app executable: {error}"))?;
    let mut command = Command::new(executable);

    command
        .arg(SEARCH_WORKER_FLAG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }

    command
        .spawn()
        .map_err(|error| format!("Failed to start search worker: {error}"))
}

fn write_worker_request(stdin: &mut impl Write, request: &SearchRequest) -> Result<(), String> {
    serde_json::to_writer(&mut *stdin, request)
        .map_err(|error| format!("Failed to serialize search request: {error}"))?;
    stdin
        .write_all(b"\n")
        .map_err(|error| format!("Failed to write search request: {error}"))?;
    stdin
        .flush()
        .map_err(|error| format!("Failed to flush search request: {error}"))
}

fn drain_worker_stderr(stderr: impl Read + Send + 'static) {
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
        }
    });
}

fn run_grep_search(
    event_sink: SearchEventSink,
    request: SearchRequest,
    cancelled: Arc<AtomicBool>,
) -> Result<SearchResult, String> {
    let started_at = Instant::now();
    let SearchRequest {
        search_id,
        root_path,
        query,
        regex,
        case_sensitive,
        binary_files,
    } = request;
    let root = PathBuf::from(root_path);
    let trimmed_query = query.trim().to_string();

    let indexed = evidence::indexed_metadata(&root)?.is_some();
    if !indexed && !root.is_dir() && !root.is_file() {
        return Err("Search root is not a file or directory.".to_string());
    }

    if trimmed_query.is_empty() {
        return Ok(SearchResult {
            matches: Vec::new(),
            elapsed_ms: 0,
            cancelled: false,
            scanned_files: 0,
            total_files: 0,
            total_complete: true,
        });
    }

    let matcher = build_grep_matcher(&trimmed_query, regex, case_sensitive)
        .map_err(|error| format!("Failed to build grep matcher: {error}"))?;

    if indexed {
        evidence::visit_files(&root, |path| {
            if cancelled.load(Ordering::Relaxed) {
                return Err("Search cancelled".into());
            }
            evidence::ensure_local(path, &cancelled)?;
            Ok(())
        })?;
    }

    if root.is_file() {
        let mut searcher = build_grep_searcher(binary_files);
        let mut result_emitter =
            BatchedSearchSummaryEmitter::new(event_sink.clone(), search_id.clone(), started_at);

        event_sink.emit_progress(&search_id, 0, 1, false, started_at.elapsed().as_millis());

        if !cancelled.load(Ordering::Relaxed) {
            let mut sink = CultivatorGrepSink {
                path: &root,
                matcher: &matcher,
                result_emitter: &mut result_emitter,
                cancelled: cancelled.as_ref(),
            };

            search_file_with_cancellation(
                &mut searcher,
                &matcher,
                &root,
                &mut sink,
                cancelled.as_ref(),
            )
            .map_err(|error| format!("Failed to search file '{}': {error}", root.display()))?;
        }
        result_emitter.flush();

        let was_cancelled = cancelled.load(Ordering::SeqCst);

        event_sink.emit_progress(&search_id, 1, 1, true, started_at.elapsed().as_millis());

        return Ok(SearchResult {
            matches: Vec::new(),
            elapsed_ms: started_at.elapsed().as_millis(),
            cancelled: was_cancelled,
            scanned_files: 1,
            total_files: 1,
            total_complete: true,
        });
    }

    let (message_sender, message_receiver) = mpsc::channel::<GrepSearchMessage>();
    let worker_sender = message_sender.clone();
    let worker_cancelled = cancelled.clone();
    let worker_query = trimmed_query.clone();
    let worker_event_sink = event_sink.clone();
    let worker_search_id = search_id.clone();
    let worker_handle = std::thread::spawn(move || {
        let thread_count = search_worker_thread_count();
        let mut walker = WalkBuilder::new(root);

        walker
            .threads(thread_count)
            .hidden(false)
            .ignore(false)
            .parents(false)
            .git_global(false)
            .git_ignore(false)
            .git_exclude(false);

        walker.build_parallel().run(|| {
            let mut batch_sender = BatchedGrepSender::new(worker_sender.clone());
            let mut result_emitter = BatchedSearchSummaryEmitter::new(
                worker_event_sink.clone(),
                worker_search_id.clone(),
                started_at,
            );
            let matcher = build_grep_matcher(&worker_query, regex, case_sensitive)
                .expect("grep matcher was validated before the parallel search started");
            let mut searcher = build_grep_searcher(binary_files);
            let cancelled = worker_cancelled.clone();

            Box::new(move |entry| {
                if cancelled.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }

                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        eprintln!("{error}");
                        return WalkState::Continue;
                    }
                };

                if !entry
                    .file_type()
                    .is_some_and(|file_type| file_type.is_file())
                {
                    return WalkState::Continue;
                }

                let path = entry.into_path();
                let mut sink = CultivatorGrepSink {
                    path: &path,
                    matcher: &matcher,
                    result_emitter: &mut result_emitter,
                    cancelled: cancelled.as_ref(),
                };

                if let Err(error) = search_file_with_cancellation(
                    &mut searcher,
                    &matcher,
                    &path,
                    &mut sink,
                    cancelled.as_ref(),
                ) {
                    eprintln!("{}: {}", path.display(), error);
                }

                result_emitter.flush();
                batch_sender.record_file();

                if cancelled.load(Ordering::Relaxed) {
                    WalkState::Quit
                } else {
                    WalkState::Continue
                }
            })
        });
    });
    drop(message_sender);

    let mut scanned_files = 0u64;
    let mut total_files = 0u64;

    event_sink.emit_progress(&search_id, 0, 0, false, started_at.elapsed().as_millis());

    for message in message_receiver {
        match message {
            GrepSearchMessage::Batch(batch) => {
                scanned_files += batch.scanned_files;
                total_files += batch.total_files;
                event_sink.emit_progress(
                    &search_id,
                    scanned_files,
                    total_files,
                    false,
                    started_at.elapsed().as_millis(),
                );
            }
        }
    }

    worker_handle
        .join()
        .map_err(|_| "Parallel grep worker panicked.".to_string())?;

    let was_cancelled = cancelled.load(Ordering::SeqCst);

    event_sink.emit_progress(
        &search_id,
        scanned_files,
        total_files,
        true,
        started_at.elapsed().as_millis(),
    );

    Ok(SearchResult {
        matches: Vec::new(),
        elapsed_ms: started_at.elapsed().as_millis(),
        cancelled: was_cancelled,
        scanned_files,
        total_files,
        total_complete: true,
    })
}

fn build_grep_matcher(
    query: &str,
    regex: bool,
    case_sensitive: bool,
) -> Result<RegexMatcher, grep::regex::Error> {
    RegexMatcherBuilder::new()
        .case_insensitive(!case_sensitive)
        .fixed_strings(!regex)
        .build(query)
}

fn search_worker_thread_count() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |parallelism| parallelism.get())
        .min(12)
}

fn build_grep_searcher(binary_files: bool) -> Searcher {
    SearcherBuilder::new()
        .line_number(true)
        .binary_detection(if binary_files {
            BinaryDetection::none()
        } else {
            BinaryDetection::quit(b'\x00')
        })
        .build()
}

fn search_file_with_cancellation(
    searcher: &mut Searcher,
    matcher: &RegexMatcher,
    path: &Path,
    sink: &mut CultivatorGrepSink<'_>,
    cancelled: &AtomicBool,
) -> Result<(), io::Error> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }

    let result = searcher.search_path(matcher, path, sink);

    if cancelled.load(Ordering::SeqCst) {
        Ok(())
    } else {
        result
    }
}

struct CultivatorGrepSink<'a> {
    path: &'a Path,
    matcher: &'a RegexMatcher,
    result_emitter: &'a mut BatchedSearchSummaryEmitter,
    cancelled: &'a AtomicBool,
}

impl Sink for CultivatorGrepSink<'_> {
    type Error = io::Error;

    fn begin(&mut self, _searcher: &Searcher) -> Result<bool, Self::Error> {
        Ok(!self.cancelled.load(Ordering::Relaxed))
    }

    fn matched(
        &mut self,
        _searcher: &Searcher,
        matched: &SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Ok(false);
        }

        let line_number = matched.line_number().unwrap_or(0);
        let line_bytes = trim_line_ending_bytes(matched.bytes());
        let context = String::from_utf8_lossy(line_bytes).to_string();
        let path = self.path.to_string_lossy().to_string();
        let file = display_name(self.path);
        let kind = file_kind_label(self.path);
        let cancelled = self.cancelled;
        let result_emitter = &mut *self.result_emitter;
        let mut match_index = 0usize;

        self.matcher
            .find_iter(line_bytes, |submatch| {
                if cancelled.load(Ordering::Relaxed) {
                    return false;
                }

                let column = submatch.start() as u64 + 1;
                let matched_text = String::from_utf8_lossy(&line_bytes[submatch]).to_string();
                let id = format!("{path}:{line_number}:{column}:{match_index}");
                match_index += 1;

                result_emitter.record_match(SearchMatch {
                    id,
                    file: file.clone(),
                    path: path.clone(),
                    line: line_number,
                    column,
                    kind: kind.clone(),
                    matched_text,
                    context: context.clone(),
                });

                !cancelled.load(Ordering::Relaxed)
            })
            .map_err(|error| io::Error::other(error.to_string()))?;

        Ok(!self.cancelled.load(Ordering::Relaxed))
    }

    fn binary_data(
        &mut self,
        _searcher: &Searcher,
        _binary_byte_offset: u64,
    ) -> Result<bool, Self::Error> {
        Ok(!self.cancelled.load(Ordering::Relaxed))
    }

    fn finish(&mut self, _searcher: &Searcher, _finish: &SinkFinish) -> Result<(), Self::Error> {
        Ok(())
    }
}

struct CollectingGrepSink<'a> {
    path: &'a Path,
    matcher: &'a RegexMatcher,
    matches: &'a mut Vec<SearchMatch>,
}

impl Sink for CollectingGrepSink<'_> {
    type Error = io::Error;

    fn matched(
        &mut self,
        _searcher: &Searcher,
        matched: &SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        let line_number = matched.line_number().unwrap_or(0);
        let line_bytes = trim_line_ending_bytes(matched.bytes());
        let context = String::from_utf8_lossy(line_bytes).to_string();
        let path = self.path.to_string_lossy().to_string();
        let file = display_name(self.path);
        let kind = file_kind_label(self.path);
        let mut match_index = 0usize;

        self.matcher
            .find_iter(line_bytes, |submatch| {
                let column = submatch.start() as u64 + 1;
                let matched_text = String::from_utf8_lossy(&line_bytes[submatch]).to_string();
                let id = format!("{path}:{line_number}:{column}:{match_index}");
                match_index += 1;

                self.matches.push(SearchMatch {
                    id,
                    file: file.clone(),
                    path: path.clone(),
                    line: line_number,
                    column,
                    kind: kind.clone(),
                    matched_text,
                    context: context.clone(),
                });

                true
            })
            .map_err(|error| io::Error::other(error.to_string()))?;

        Ok(true)
    }
}

fn trim_line_ending_bytes(bytes: &[u8]) -> &[u8] {
    if bytes.ends_with(b"\r\n") {
        &bytes[..bytes.len().saturating_sub(2)]
    } else if bytes.ends_with(b"\n") {
        &bytes[..bytes.len().saturating_sub(1)]
    } else {
        bytes
    }
}

#[tauri::command]
async fn list_sqlite_tables(path: String) -> Result<Vec<SqliteTableSummary>, String> {
    let pool = open_readonly_sqlite_database(&path).await?;
    let rows = sqlx::query(
        r#"
          SELECT name, type
          FROM sqlite_schema
          WHERE type IN ('table', 'view')
            AND name NOT LIKE 'sqlite_%'
          ORDER BY name COLLATE NOCASE
        "#,
    )
    .fetch_all(&pool)
    .await
    .map_err(|error| format!("Failed to list SQLite tables: {error}"))?;
    let mut tables = Vec::with_capacity(rows.len());

    for row in rows {
        let name: String = row.get("name");
        let table_type: String = row.get("type");
        let row_count = count_sqlite_table_rows(&pool, &name).await.unwrap_or(0);

        tables.push(SqliteTableSummary {
            name,
            table_type,
            row_count,
        });
    }

    Ok(tables)
}

#[tauri::command]
async fn read_sqlite_table_rows(
    path: String,
    table: String,
    limit: i64,
    offset: i64,
) -> Result<SqliteTableRows, String> {
    let pool = open_readonly_sqlite_database(&path).await?;
    let table = table.trim();

    if table.is_empty() {
        return Err("Table name is required.".to_string());
    }

    ensure_sqlite_table_exists(&pool, table).await?;

    let limit = limit.clamp(1, 500);
    let offset = offset.max(0);
    let table_identifier = quote_sqlite_identifier(table);
    let total_rows = count_sqlite_table_rows(&pool, table).await?;
    let columns = sqlite_table_columns(&pool, table).await?;
    let rows = sqlx::query(&format!(
        "SELECT * FROM {table_identifier} LIMIT $1 OFFSET $2"
    ))
    .bind(limit)
    .bind(offset)
    .fetch_all(&pool)
    .await
    .map_err(|error| format!("Failed to read SQLite table rows: {error}"))?;
    let values = rows
        .iter()
        .map(sqlite_row_to_json_values)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(SqliteTableRows {
        columns,
        rows: values,
        total_rows,
    })
}

async fn open_readonly_sqlite_database(path: &str) -> Result<SqlitePool, String> {
    let owned = path.to_string();
    // Databases inside ZIPs and disk images are virtual paths; open the extracted local copy
    // (staged together with any -wal/-shm/-journal companions), not the virtual path.
    let path = tokio::task::spawn_blocking(move || {
        evidence::ensure_family(Path::new(&owned), &AtomicBool::new(false))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !path.is_file() {
        return Err("SQLite path is not a file.".to_string());
    }

    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .create_if_missing(false)
        .busy_timeout(Duration::from_secs(5));

    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(|error| format!("Failed to open SQLite database: {error}"))
}

async fn ensure_sqlite_table_exists(pool: &SqlitePool, table: &str) -> Result<(), String> {
    let exists: i64 = sqlx::query_scalar(
        r#"
          SELECT COUNT(*)
          FROM sqlite_schema
          WHERE type IN ('table', 'view')
            AND name = $1
          LIMIT 1
        "#,
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .map_err(|error| format!("Failed to inspect SQLite schema: {error}"))?;

    if exists == 0 {
        return Err(format!("SQLite table '{table}' was not found."));
    }

    Ok(())
}

async fn count_sqlite_table_rows(pool: &SqlitePool, table: &str) -> Result<i64, String> {
    let table_identifier = quote_sqlite_identifier(table);

    sqlx::query_scalar::<_, i64>(&format!("SELECT COUNT(*) FROM {table_identifier}"))
        .fetch_one(pool)
        .await
        .map_err(|error| format!("Failed to count SQLite table rows: {error}"))
}

async fn sqlite_table_columns(pool: &SqlitePool, table: &str) -> Result<Vec<String>, String> {
    let table_identifier = quote_sqlite_identifier(table);
    let rows = sqlx::query(&format!("PRAGMA table_info({table_identifier})"))
        .fetch_all(pool)
        .await
        .map_err(|error| format!("Failed to inspect SQLite table columns: {error}"))?;

    Ok(rows
        .into_iter()
        .map(|row| row.get::<String, _>("name"))
        .collect())
}

fn quote_sqlite_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn sqlite_row_to_json_values(row: &sqlx::sqlite::SqliteRow) -> Result<Vec<JsonValue>, String> {
    (0..row.columns().len())
        .map(|index| sqlite_cell_to_json_value(row, index))
        .collect()
}

fn sqlite_cell_to_json_value(
    row: &sqlx::sqlite::SqliteRow,
    index: usize,
) -> Result<JsonValue, String> {
    let raw = row
        .try_get_raw(index)
        .map_err(|error| format!("Failed to read SQLite cell: {error}"))?;

    if raw.is_null() {
        return Ok(JsonValue::Null);
    }

    match raw.type_info().name() {
        "INTEGER" => row
            .try_get::<i64, _>(index)
            .map(JsonValue::from)
            .map_err(|error| format!("Failed to decode SQLite integer: {error}")),
        "REAL" => row
            .try_get::<f64, _>(index)
            .map(JsonValue::from)
            .map_err(|error| format!("Failed to decode SQLite real: {error}")),
        "BLOB" => row
            .try_get::<Vec<u8>, _>(index)
            .map(|bytes| JsonValue::String(format!("<blob {} bytes>", bytes.len())))
            .map_err(|error| format!("Failed to decode SQLite blob: {error}")),
        _ => row
            .try_get::<String, _>(index)
            .map(JsonValue::from)
            .map_err(|error| format!("Failed to decode SQLite text: {error}")),
    }
}

fn build_tree_node(path: &Path, depth: usize) -> Result<DirectoryTreeNode, String> {
    if let Some(metadata) = evidence::indexed_metadata(path)? {
        let entries = evidence::indexed_entries(path, false)?.unwrap_or_default();
        let children = if depth < MAX_TREE_DEPTH
            && metadata.metadata.kind == inodex::filesystem::FileKind::Directory
        {
            Some(
                entries
                    .iter()
                    .take(MAX_DIRECTORY_CHILDREN)
                    .filter_map(|entry| build_tree_node(entry.local_path.as_ref()?, depth + 1).ok())
                    .collect(),
            )
        } else {
            None
        };
        return Ok(DirectoryTreeNode {
            id: path.to_string_lossy().into_owned(),
            name: metadata.evidence_path.rsplit('/').find(|part| !part.is_empty())
                .map(str::to_owned).unwrap_or_else(|| display_name(path)),
            path: path.to_string_lossy().into_owned(),
            kind: if metadata.metadata.kind == inodex::filesystem::FileKind::Directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            files: entries.len(),
            children,
        });
    }
    let metadata = fs::metadata(path)
        .map_err(|error| format!("Failed to read path metadata '{}': {error}", path.display()))?;

    if metadata.is_file() {
        return Ok(DirectoryTreeNode {
            id: path.to_string_lossy().to_string(),
            name: display_name(path),
            path: path.to_string_lossy().to_string(),
            kind: EntryKind::File,
            files: 0,
            children: None,
        });
    }

    let children = if depth < MAX_TREE_DEPTH {
        let mut entries = read_sorted_entries(path)?
            .into_iter()
            .take(MAX_DIRECTORY_CHILDREN)
            .filter_map(|entry| build_tree_node(&entry.path(), depth + 1).ok())
            .collect::<Vec<_>>();

        if entries.is_empty() {
            None
        } else {
            entries.shrink_to_fit();
            Some(entries)
        }
    } else {
        None
    };

    Ok(DirectoryTreeNode {
        id: path.to_string_lossy().to_string(),
        name: display_name(path),
        path: path.to_string_lossy().to_string(),
        kind: EntryKind::Directory,
        files: count_immediate_children(path).unwrap_or(0),
        children,
    })
}

fn list_immediate_entries(path: &Path) -> Result<Vec<DirectoryEntry>, String> {
    if let Some(entries) = evidence::indexed_entries(path, false)? {
        let mut entries = entries
            .into_iter()
            .take(MAX_LIST_ENTRIES)
            .filter_map(|entry| build_directory_entry(entry.local_path.as_ref()?).ok())
            .collect::<Vec<_>>();
        sort_directory_entries(&mut entries);
        return Ok(entries);
    }
    let entries = read_sorted_entries(path)?
        .into_iter()
        .take(MAX_LIST_ENTRIES)
        .filter_map(|entry| build_directory_entry(&entry.path()).ok())
        .collect::<Vec<_>>();

    Ok(entries)
}

fn list_file_view_entries_page_impl(
    roots: Vec<String>,
    view_id: &str,
    offset: usize,
    limit: Option<usize>,
) -> Result<FileViewEntriesPage, String> {
    let limit = limit
        .unwrap_or(MAX_FILE_VIEW_ENTRIES)
        .clamp(1, MAX_FILE_VIEW_ENTRIES);
    let mut entries = Vec::new();
    let mut total_count = 0usize;
    let mut seen_paths = HashSet::new();

    for root in roots {
        let root = PathBuf::from(root);

        if let Some(files) = evidence::indexed_entries(&root, true)? {
            for file in files {
                if file.metadata.kind != inodex::filesystem::FileKind::File {
                    continue;
                }
                let path = file.local_path.as_ref().unwrap();
                if !seen_paths.insert(path.clone())
                    || !file_matches_view(path, file.metadata.size, view_id)
                {
                    continue;
                }
                let index = total_count;
                total_count += 1;
                if index >= offset && entries.len() < limit {
                    entries.push(build_directory_entry(path)?);
                }
            }
            continue;
        }
        if !root.exists() {
            continue;
        }

        let walker = WalkBuilder::new(root)
            .hidden(false)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .build();

        for result in walker {
            let Ok(entry) = result else {
                continue;
            };
            let path = entry.path();

            if !path.is_file() || !seen_paths.insert(path.to_path_buf()) {
                continue;
            }

            let Ok(metadata) = fs::metadata(path) else {
                continue;
            };

            if !file_matches_view(path, metadata.len(), view_id) {
                continue;
            }

            let matched_index = total_count;
            total_count += 1;

            if matched_index < offset || entries.len() >= limit {
                continue;
            }

            if let Ok(directory_entry) = build_directory_entry(path) {
                entries.push(directory_entry);
            }
        }
    }

    // Autopsy keeps result views bounded by page. We sort the current page for a
    // predictable table without retaining every matching file in memory.
    sort_directory_entries(&mut entries);

    Ok(FileViewEntriesPage {
        entries,
        total_count,
        offset,
        limit,
        has_next_page: offset.saturating_add(limit) < total_count,
    })
}

#[cfg(test)]
fn build_file_view_index_impl(roots: Vec<String>) -> Result<FileViewIndex, String> {
    build_file_view_index_with_cancellation(roots, &|| false)
}

fn build_file_view_index_with_cancellation(
    roots: Vec<String>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<FileViewIndex, String> {
    let checkpoint = || {
        if cancelled() {
            Err("File View indexing cancelled.".to_string())
        } else {
            Ok(())
        }
    };
    checkpoint()?;
    let mut view_entries = file_view_index_template();
    let mut view_counts = file_view_count_template();
    let mut seen_paths = HashSet::new();

    for root in roots {
        checkpoint()?;
        let root = PathBuf::from(root);

        if let Some(files) = evidence::indexed_entries(&root, true)? {
            for file in files {
                checkpoint()?;
                if file.metadata.kind != inodex::filesystem::FileKind::File {
                    continue;
                }
                let path = file.local_path.as_ref().unwrap();
                if !seen_paths.insert(path.clone()) {
                    continue;
                }
                for view_id in matching_file_view_ids(path, file.metadata.size) {
                    if let Some(count) = view_counts.get_mut(view_id) {
                        *count += 1;
                    }
                    if let Some(entries) = view_entries.get_mut(view_id) {
                        if entries.len() < MAX_FILE_VIEW_ENTRIES {
                            entries.push(build_directory_entry(path)?);
                        }
                    }
                }
            }
            continue;
        }
        if !root.exists() {
            continue;
        }

        let walker = WalkBuilder::new(root)
            .hidden(false)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .build();

        for result in walker {
            checkpoint()?;
            let Ok(entry) = result else {
                continue;
            };
            let path = entry.path();

            if !path.is_file() || !seen_paths.insert(path.to_path_buf()) {
                continue;
            }

            let Ok(metadata) = fs::metadata(path) else {
                continue;
            };
            let matching_view_ids = matching_file_view_ids(path, metadata.len());

            if matching_view_ids.is_empty() {
                continue;
            }

            let Ok(directory_entry) = build_directory_entry(path) else {
                continue;
            };

            for view_id in matching_view_ids {
                if let Some(count) = view_counts.get_mut(view_id) {
                    *count += 1;
                }

                if let Some(entries) = view_entries.get_mut(view_id) {
                    if entries.len() < MAX_FILE_VIEW_ENTRIES {
                        entries.push(directory_entry.clone());
                    }
                }
            }
        }
    }

    for entries in view_entries.values_mut() {
        checkpoint()?;
        sort_directory_entries(entries);
    }

    Ok(FileViewIndex {
        entries: view_entries,
        counts: view_counts,
    })
}

fn file_view_index_template() -> HashMap<String, Vec<DirectoryEntry>> {
    ALL_FILE_VIEW_IDS
        .iter()
        .map(|view_id| (view_id.to_string(), Vec::new()))
        .collect()
}

fn file_view_count_template() -> HashMap<String, usize> {
    ALL_FILE_VIEW_IDS
        .iter()
        .map(|view_id| (view_id.to_string(), 0))
        .collect()
}

fn sort_directory_entries(entries: &mut [DirectoryEntry]) {
    entries.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.path.cmp(&right.path))
    });
}

fn matching_file_view_ids(path: &Path, size: u64) -> Vec<&'static str> {
    ALL_FILE_VIEW_IDS
        .iter()
        .copied()
        .filter(|view_id| file_matches_view(path, size, view_id))
        .collect()
}

fn file_matches_view(path: &Path, size: u64, view_id: &str) -> bool {
    match view_id {
        "file-types:extension:images" => extension_is(path, IMAGE_EXTENSIONS),
        "file-types:extension:videos" => extension_is(path, VIDEO_EXTENSIONS),
        "file-types:extension:audio" => extension_is(path, AUDIO_EXTENSIONS),
        "file-types:extension:archives" => extension_is(path, ARCHIVE_EXTENSIONS),
        "file-types:extension:databases" => extension_is(path, DATABASE_EXTENSIONS),
        "file-types:extension:documents" => extension_is(path, DOCUMENT_EXTENSIONS),
        "file-types:extension:documents:html" => extension_is(path, &["htm", "html"]),
        "file-types:extension:documents:office" => {
            extension_is(path, &["doc", "docx", "odt", "xls", "xlsx", "ppt", "pptx"])
        }
        "file-types:extension:documents:pdf" => extension_is(path, &["pdf"]),
        "file-types:extension:documents:text" => extension_is(path, &["txt"]),
        "file-types:extension:documents:rtf" => extension_is(path, &["rtf"]),
        "file-types:extension:executables" => extension_is(path, EXECUTABLE_EXTENSIONS),
        "file-types:extension:executables:exe" => extension_is(path, &["exe"]),
        "file-types:extension:executables:msi" => extension_is(path, &["msi"]),
        "file-types:extension:executables:dll" => extension_is(path, &["dll"]),
        "file-types:extension:executables:bat" => extension_is(path, &["bat"]),
        "file-types:extension:executables:cmd" => extension_is(path, &["cmd"]),
        "file-types:extension:executables:com" => extension_is(path, &["com"]),
        "file-types:extension:executables:reg" => extension_is(path, &["reg"]),
        "file-types:extension:executables:scr" => extension_is(path, &["scr"]),
        "file-types:extension:executables:ini" => extension_is(path, &["ini"]),
        "file-types:mime:image" => {
            inferred_mime_type(path).is_some_and(|mime| mime.starts_with("image/"))
        }
        "file-types:mime:video" => {
            inferred_mime_type(path).is_some_and(|mime| mime.starts_with("video/"))
        }
        "file-types:mime:audio" => {
            inferred_mime_type(path).is_some_and(|mime| mime.starts_with("audio/"))
        }
        "file-types:mime:text" => {
            inferred_mime_type(path).is_some_and(|mime| mime.starts_with("text/"))
        }
        "file-types:mime:application" => {
            inferred_mime_type(path).is_some_and(|mime| mime.starts_with("application/"))
        }
        "file-types:mime:image:jpeg" => inferred_mime_type(path) == Some("image/jpeg"),
        "file-types:mime:image:png" => inferred_mime_type(path) == Some("image/png"),
        "file-types:mime:image:gif" => inferred_mime_type(path) == Some("image/gif"),
        "file-types:mime:image:webp" => inferred_mime_type(path) == Some("image/webp"),
        "file-types:mime:video:mp4" => inferred_mime_type(path) == Some("video/mp4"),
        "file-types:mime:audio:mpeg" => inferred_mime_type(path) == Some("audio/mpeg"),
        "file-types:mime:text:plain" => inferred_mime_type(path) == Some("text/plain"),
        "file-types:mime:text:html" => inferred_mime_type(path) == Some("text/html"),
        "file-types:mime:application:pdf" => inferred_mime_type(path) == Some("application/pdf"),
        "file-types:mime:application:zip" => inferred_mime_type(path) == Some("application/zip"),
        "deleted:all" | "deleted:file-system" => looks_like_deleted_file(path),
        "file-size:50-200mb" => (50_000_000..200_000_000).contains(&size),
        "file-size:200mb-1gb" => (200_000_000..1_000_000_000).contains(&size),
        "file-size:1gb-plus" => size >= 1_000_000_000,
        _ => false,
    }
}

fn extension_is(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            extensions
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        })
        .unwrap_or(false)
}

fn inferred_mime_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();

    match extension.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "tif" | "tiff" => Some("image/tiff"),
        "heic" => Some("image/heic"),
        "heif" | "hif" => Some("image/heif"),
        "avif" => Some("image/avif"),
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "avi" => Some("video/x-msvideo"),
        "mkv" => Some("video/x-matroska"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "caf" => Some("audio/x-caf"),
        "flac" => Some("audio/flac"),
        "txt" | "log" => Some("text/plain"),
        "htm" | "html" => Some("text/html"),
        "csv" => Some("text/csv"),
        "json" => Some("application/json"),
        "pdf" => Some("application/pdf"),
        "zip" => Some("application/zip"),
        "7z" => Some("application/x-7z-compressed"),
        "rar" => Some("application/vnd.rar"),
        "sqlite" | "db" => Some("application/vnd.sqlite3"),
        "exe" | "dll" | "com" => Some("application/vnd.microsoft.portable-executable"),
        "bat" | "cmd" => Some("text/x-msdos-batch"),
        _ => None,
    }
}

fn looks_like_deleted_file(path: &Path) -> bool {
    let normalized = path.to_string_lossy().to_ascii_lowercase();
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    normalized.contains("$recycle.bin")
        || normalized.contains("/.trash")
        || normalized.contains("\\.trash")
        || file_name.starts_with("$i")
        || file_name.starts_with("$r")
}

fn build_directory_entry(path: &Path) -> Result<DirectoryEntry, String> {
    if let Some(entry) = zip_browser::describe(path)? { return Ok(entry); }
    if let Some(file) = evidence::indexed_metadata(path)? {
        let directory = file.metadata.kind == inodex::filesystem::FileKind::Directory;
        return Ok(DirectoryEntry {
            display_path: Some(file.evidence_path.clone()),
            id: path.to_string_lossy().into_owned(),
            name: file.evidence_path.rsplit('/').find(|part| !part.is_empty())
                .map(str::to_owned).unwrap_or_else(|| display_name(path)),
            path: path.to_string_lossy().into_owned(),
            kind: if directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: (!directory).then_some(file.metadata.size),
            modified_ms: file
                .metadata
                .times
                .modified
                .filter(|t| t.seconds >= 0)
                .map(|t| t.seconds as u128 * 1000 + t.nanos as u128 / 1_000_000),
            child_count: if directory {
                Some(
                    evidence::indexed_entries(path, false)?
                        .unwrap_or_default()
                        .len(),
                )
            } else {
                None
            },
        });
    }
    let metadata = fs::metadata(path)
        .map_err(|error| format!("Failed to read path metadata '{}': {error}", path.display()))?;
    let is_directory = metadata.is_dir();
    let modified_ms = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis());

    Ok(DirectoryEntry {
        display_path: None,
        id: path.to_string_lossy().to_string(),
        name: display_name(path),
        path: path.to_string_lossy().to_string(),
        kind: if is_directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        size: if metadata.is_file() {
            Some(metadata.len())
        } else {
            None
        },
        modified_ms,
        child_count: if is_directory {
            count_immediate_children(path)
        } else {
            None
        },
    })
}

fn read_sorted_entries(path: &Path) -> Result<Vec<fs::DirEntry>, String> {
    let mut entries = fs::read_dir(path)
        .map_err(|error| format!("Failed to read directory: {error}"))?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();

    entries.sort_by_key(|entry| {
        let is_file = entry
            .file_type()
            .map(|file_type| file_type.is_file())
            .unwrap_or(true);
        (is_file, entry.file_name().to_string_lossy().to_lowercase())
    });

    Ok(entries)
}

fn count_immediate_children(path: &Path) -> Option<usize> {
    fs::read_dir(path).ok().map(|entries| entries.count())
}

fn emit_search_progress(
    app_handle: &tauri::AppHandle,
    search_id: &str,
    scanned_files: u64,
    total_files: u64,
    total_complete: bool,
    elapsed_ms: u128,
) {
    let _ = app_handle.emit(
        SEARCH_PROGRESS_EVENT,
        SearchProgress {
            search_id: search_id.to_string(),
            scanned_files,
            total_files,
            total_complete,
            elapsed_ms,
        },
    );
}

fn emit_worker_output(stdout: &Arc<Mutex<io::Stdout>>, output: &SearchWorkerOutput) {
    let Ok(mut stdout) = stdout.lock() else {
        return;
    };

    if serde_json::to_writer(&mut *stdout, output).is_ok() {
        let _ = stdout.write_all(b"\n");
        let _ = stdout.flush();
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn sanitize_case_folder_name(case_name: &str) -> String {
    let sanitized = case_name
        .trim()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, ' ' | '-' | '_' | '.') {
                character
            } else {
                '-'
            }
        })
        .collect::<String>();

    sanitized
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(['.', ' ', '-'])
        .to_string()
}

fn next_available_case_path(parent_path: &Path, folder_name: &str) -> PathBuf {
    let mut candidate = parent_path.join(folder_name);
    let mut suffix = 2;

    while candidate.exists() {
        candidate = parent_path.join(format!("{folder_name}-{suffix}"));
        suffix += 1;
    }

    candidate
}

fn file_kind_label(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .filter(|extension| !extension.is_empty())
        .unwrap_or_else(|| "File".to_string())
}

pub fn is_search_worker_process() -> bool {
    std::env::args().any(|argument| argument == SEARCH_WORKER_FLAG)
}

pub fn run_search_worker_stdio() -> i32 {
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let request = match serde_json::from_reader::<_, SearchRequest>(io::stdin().lock()) {
        Ok(request) => request,
        Err(error) => {
            emit_worker_output(
                &stdout,
                &SearchWorkerOutput::Error(format!(
                    "Failed to read search worker request: {error}"
                )),
            );
            return 1;
        }
    };
    let cancelled = Arc::new(AtomicBool::new(false));

    match run_grep_search(SearchEventSink::Stdout(stdout.clone()), request, cancelled) {
        Ok(result) => {
            emit_worker_output(&stdout, &SearchWorkerOutput::Done(result));
            0
        }
        Err(error) => {
            emit_worker_output(&stdout, &SearchWorkerOutput::Error(error));
            1
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("thumbnail", |_context, request, responder| {
            let path = request.uri().path().to_owned();
            tauri::async_runtime::spawn(async move {
                responder.respond(plugins::thumbnail_cache::serve(&path).await);
            });
        })
        .manage(jobs::JobManager::new())
        .setup(|app| {
            let handle = app.handle().clone();
            zip_browser::initialize(handle.path().app_cache_dir()?.join("zip-browser"));
            let mcp_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                mcp_handle.state::<mcp::Service>().initialize(&mcp_handle).await;
            });
            indexing::vectors::initialize(plugins::python_runtime_directory(&handle)?);
            tauri::async_runtime::spawn(async move {
                if let Err(error) = plugins::initialize_job_manager(&handle).await {
                    eprintln!("Plugin scheduler recovery failed: {error}");
                }
            });
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_sql::Builder::default().build())
        .manage(SearchRegistry::default())
        .manage(mcp::Service::default())
        .invoke_handler(tauri::generate_handler![
            discovery::binary::discovery_decode_bytes,
            discovery::differential::discovery_compare,
            discovery::specification::discovery_propose_specification,
            discovery::specification::discovery_validate_specification,
            discovery::specification::discovery_approve_specification,
            discovery::research::discovery_files,
            discovery::research::discovery_profile,
            discovery::research::discovery_sample,
            discovery::research::discovery_bytes,
            discovery::research::discovery_candidate,
            discovery::research::discovery_hypothesis,
            discovery::discovery_scan,
            discovery::discovery_dashboard,
            discovery::discovery_review,
            zip_browser::zip_directory_page,
            mcp::mcp_status,
            mcp::mcp_start,
            mcp::mcp_stop,
            mcp::mcp_save_settings,
            indexing::configure_case_indexer,
            indexing::case_indexer_status,
            indexing::request_case_index,
            indexing::case_indexer_activity,
            indexing::search::search_case_index,
            indexing::vectors::search_case_vectors,
            indexing::vectors::vector_index_status,
            indexing::images::image_vector_status,
            indexing::images::index_case_images,
            indexing::images::cancel_image_index,
            chat::ask_case_chat,
            chat::cancel_case_chat,
            chat::images::case_chat_image_source,
            chat::store::case_chat_history,
            chat::store::delete_case_chat,
            evidence::import_evidence,
            evidence::ensure_evidence_file,
            preview::video::prepare_video_preview,
            preview::audio_playback::prepare_audio_preview,
            preview::audio_playback::cancel_audio_preview,
            evidence::cancel_evidence_import,
            evidence::inspect_evidence_image,
            evidence::commit_evidence_import,
            evidence::discard_evidence_import,
            list_directory,
            list_directory_entries,
            describe_paths,
            list_file_view_entries_page,
            build_file_view_index,
            file_view_scan::cancel_file_view_index,
            list_python_plugins,
            python_runtime_status,
            prepare_python_runtime,
            plugin_model_settings,
            download_plugin_model,
            cancel_plugin_model_download,
            list_python_plugin_folders,
            open_python_plugin_directory,
            open_python_plugin_directory_in_vscode,
            open_python_api_guide,
            create_python_plugin,
            create_python_plugin_folder,
            delete_python_plugin,
            move_python_plugin,
            export_python_plugins,
            import_python_plugins,
            list_plugin_jobs,
            list_plugin_logs,
            list_plugin_artifacts,
            plugins::timeline::sync_artifact_timeline,
            plugins::timeline::artifact_timeline_page,
            plugins::timeline::artifact_timeline_overview,
            plugins::timeline::artifact_timeline_detail,
            drone::list_drone_flights,
            drone::open_drone_flight,
            drone::drone_telemetry_page,
            drone::export_drone_csv,
            mapping::export_map_html,
            reports::case_report_catalog,
            reports::list_case_reports,
            reports::generate_case_report,
            reports::open_case_report,
            artifact_view::list_artifact_summaries,
            artifact_view::artifact_view_page,
            artifact_view::artifact_payload_page,
            artifact_view::source_metadata::artifact_source_metadata,
            artifact_view::artifact_row_sources,
            artifact_view::tags::artifact_row_tags,
            artifact_view::tags::tagged_artifact_catalog,
            artifact_view::tags::set_artifact_row_tag,
            artifact_view::tags::artifact_table_tags,
            artifact_view::tags::set_artifact_table_tag,
            artifact_view::cancel_artifact_view,
            delete_plugin_artifact,
            delete_plugin_artifacts,
            list_media_gallery,
            list_media_gallery_page,
            list_media_directories,
            plugins::media_hashsets::list_media_hashsets,
            plugins::media_hashsets::import_media_hashset,
            plugins::media_hashsets::list_media_hashset_runs,
            plugins::media_hashsets::start_media_hashset_scan,
            plugins::media_hashsets::cancel_media_hashset_scan,
            plugins::media_hashsets::list_hashset_hit_media_page,
            set_media_classification,
            list_custom_classifications,
            save_custom_classification,
            delete_custom_classification,
            list_file_view_media_page,
            load_media_details,
            render_media_thumbnail,
            update_media_thumbnail,
            configure_thumbnail_memory,
            tauri_commands::read_cached_media_thumbnails,
            tauri_commands::prepare_case_thumbnails,
            tauri_commands::get_thumbnail_preparation_status,
            remove_datasource,
            submit_plugin_run,
            get_plugin_run,
            pause_plugin_run,
            cancel_plugin_run,
            cancel_plugin_job,
            pause_plugin_job,
            create_case_workspace,
            search_files,
            cancel_search,
            read_search_match_details,
            tauri_commands::read_text_preview,
            tauri_commands::open_text_preview,
            tauri_commands::read_text_preview_lines,
            tauri_commands::read_hex_preview,
            tauri_commands::open_hex_preview,
            tauri_commands::read_hex_preview_page,
            tauri_commands::read_file_format_preview,
            tauri_commands::read_html_preview,
            list_sqlite_tables,
            read_sqlite_table_rows
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                use tauri::Manager;
                let manager = app.state::<Arc<jobs::JobManager>>().inner().clone();
                if !manager.is_stopping() {
                    api.prevent_exit();
                    let handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        manager.shutdown().await;
                        handle.exit(code.unwrap_or(0));
                    });
                }
            }
        });
}
