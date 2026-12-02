//! Portable HTML case reports, streamed from a consistent SQLite snapshot into case-owned files.
mod artifact_values;
mod discovery;
mod artifacts;
mod data;
mod html;
mod media;
mod points;
mod satellite;
mod map_viewer;
mod interactive_maps;
mod sections;
mod storage;
mod types;
use std::{collections::HashSet, fs, io::BufWriter};
use tauri_plugin_opener::OpenerExt;
pub use types::{ReportCatalog, ReportLibrary, ReportRecord, ReportRequest};
use types::{ReportSection, SectionCount};

#[tauri::command]
pub async fn case_report_catalog(case_database_path: String) -> Result<ReportCatalog, String> {
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    let mut conn = pool.acquire().await.map_err(|e| e.to_string())?;
    let context = data::context(&mut conn).await?;
    data::catalog(&mut conn, context).await
}

#[tauri::command]
pub async fn list_case_reports(case_database_path: String) -> Result<ReportLibrary, String> {
    tauri::async_runtime::spawn_blocking(move || storage::list(&case_database_path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_case_report(
    app: tauri::AppHandle,
    case_database_path: String,
    report_id: String,
    reveal_folder: bool,
) -> Result<(), String> {
    let path = storage::resolve(&case_database_path, &report_id)?;
    let path = if reveal_folder {
        path.parent()
            .ok_or("Missing report directory")?
            .to_path_buf()
    } else {
        path
    };
    app.opener()
        .open_path(path.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn generate_case_report(
    case_database_path: String,
    mut request: ReportRequest,
) -> Result<ReportRecord, String> {
    validate(&mut request)?;
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    let mut snapshot = pool.begin().await.map_err(|e| e.to_string())?;
    let context = data::context(&mut snapshot).await?;
    // Reports cover every datasource in the case; tags and classifications do the selecting.
    request.datasource_ids = context
        .datasources
        .iter()
        .map(|source| source.id.clone())
        .collect();
    let root = storage::report_root(&case_database_path)?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    // Resolve again after creating the directory, rejecting redirected case output paths.
    let root = storage::report_root(&case_database_path)?;
    let id = uuid::Uuid::new_v4().to_string();
    let temporary = root.join(format!(".pending-{id}"));
    let destination = root.join(&id);
    fs::create_dir(&temporary).map_err(|e| e.to_string())?;
    let result = async {
        let generated = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let path = temporary.join("report.html");
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let mut report = html::HtmlReport::new(
            BufWriter::with_capacity(128 * 1024, file),
            &request,
            &context.case,
            &generated,
            &id,
        )?;
        let mut counts = Vec::new();
        for section in &request.sections {
            let rows = sections::write_section(
                &mut snapshot,
                &mut report,
                &context,
                &request,
                *section,
                &temporary,
            )
            .await?;
            counts.push(SectionCount {
                section: *section,
                rows,
            });
        }
        let output = report.finish()?;
        output.get_ref().sync_all().map_err(|e| e.to_string())?;
        drop(output);
        snapshot.commit().await.map_err(|e| e.to_string())?;
        let (size_bytes, sha256) = storage::digest(&path)?;
        let media_files = match fs::read_dir(temporary.join(media::MEDIA_FOLDER)) {
            Ok(entries) => entries.count() as u64,
            Err(_) => 0,
        };
        let record = ReportRecord {
            id: id.clone(),
            title: request.title.clone(),
            examiner: request.examiner.clone(),
            created_at: generated,
            sections: request.sections.clone(),
            datasource_ids: request.datasource_ids.clone(),
            media_categories: request.media_categories.clone(),
            artifact_tags: request.artifact_tags.clone(),
            media_files,
            map_selection_ids: request.map_selection_ids.clone(),
            include_map: request.include_map,
            map_viewer: (!request.interactive_maps.is_empty()).then(||"maplibre".into()),
            include_satellite: request.include_map && request.include_satellite,
            counts,
            size_bytes,
            sha256,
            path: destination
                .join("report.html")
                .to_string_lossy()
                .into_owned(),
        };
        let metadata = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        fs::write(temporary.join("report.json"), metadata).map_err(|e| e.to_string())?;
        fs::rename(&temporary, &destination).map_err(|e| e.to_string())?;
        Ok(record)
    }
    .await;
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_dir_all(&temporary) {
            return Err(format!(
                "{error}; could not remove incomplete report: {cleanup}"
            ));
        }
        return Err(error);
    }
    result
}

fn validate(request: &mut ReportRequest) -> Result<(), String> {
    request.title = request.title.trim().to_owned();
    request.examiner = request.examiner.trim().to_owned();
    if request.title.is_empty() || request.title.chars().count() > 200 {
        return Err("Enter a report title of 1–200 characters.".into());
    }
    if request.examiner.chars().count() > 200 || request.notes.chars().count() > 20_000 {
        return Err("Examiner or report notes exceed the allowed length.".into());
    }
    if request.satellite_maps.len()>100 || request.satellite_maps.iter().map(|image|image.png.len()).sum::<usize>()>32*1024*1024 { return Err("Too many satellite images in one report".into()); }
    if request.interactive_maps.len()>2 || request.interactive_maps.iter().any(|map| !matches!(map.section,ReportSection::MapPoints|ReportSection::DronePoints) || map.html.len()>32*1024*1024) { return Err("Invalid interactive report map".into()); }
    let mut sections = HashSet::new();
    request.sections.retain(|section| sections.insert(*section));
    if request.sections.is_empty() {
        return Err("Select at least one report section.".into());
    }
    if request.sections.iter().any(|section| !section.generated()) {
        return Err("That report section is no longer available.".into());
    }
    let mut categories = HashSet::new();
    request
        .media_categories
        .retain(|category| categories.insert(*category));
    if request
        .media_categories
        .iter()
        .any(|category| !(0..=255).contains(category))
    {
        return Err("Invalid media classification.".into());
    }
    let mut tags = HashSet::new();
    request.artifact_tags = request
        .artifact_tags
        .iter()
        .map(|tag| tag.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|tag| !tag.is_empty() && tags.insert(tag.to_lowercase()))
        .collect();
    if request.artifact_tags.len() > 500 || request.media_categories.len() > 256 {
        return Err("Too many tags or classifications selected.".into());
    }
    if request.sections.contains(&ReportSection::Media) && request.media_categories.is_empty() {
        return Err("Select at least one media classification to export.".into());
    }
    if request.sections.contains(&ReportSection::Artifacts) && request.artifact_tags.is_empty() {
        return Err("Select at least one artifact tag to export.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
