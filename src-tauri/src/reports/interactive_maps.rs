use super::{
    html::escape,
    types::{ReportRequest, ReportSection},
};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqliteConnection};
use std::{collections::HashMap, fs, path::Path};

pub async fn write(
    conn: &mut SqliteConnection,
    request: &ReportRequest,
    section: ReportSection,
    directory: &Path,
) -> Result<Option<String>, String> {
    let Some(map) = request
        .interactive_maps
        .iter()
        .find(|map| map.section == section)
    else {
        return Ok(None);
    };
    if map.html.len() > 32 * 1024 * 1024 || map.selection_digests.len() > 10_000 {
        return Err("Interactive report map is too large".into());
    }
    let kind = if section == ReportSection::DronePoints {
        "drone"
    } else {
        "map"
    };
    let mut expected = HashMap::new();
    let rows = sqlx::query("SELECT id,payload FROM map_point_selections WHERE kind=?")
        .bind(kind)
        .fetch_all(conn)
        .await
        .map_err(|e| e.to_string())?;
    for row in rows {
        let id: String = row.get("id");
        if !request.map_selection_ids.is_empty() && !request.map_selection_ids.contains(&id) {
            continue;
        }
        let payload: String = row.get("payload");
        expected.insert(id, format!("{:x}", Sha256::digest(payload.as_bytes())));
    }
    if expected.len() != map.selection_digests.len()
        || map
            .selection_digests
            .iter()
            .any(|item| expected.remove(&item.id).as_ref() != Some(&item.sha256))
        || !expected.is_empty()
    {
        return Err(
            "Saved points changed while preparing the interactive map. Generate the report again."
                .into(),
        );
    }
    let folder = directory.join("maps");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let filename = format!("{}.html", section.id());
    fs::write(folder.join(&filename), map.html.as_bytes()).map_err(|e| e.to_string())?;
    Ok(Some(format!("<figure class=\"interactive-report-map\"><iframe src=\"maps/{filename}\" title=\"{}\" sandbox=\"allow-scripts\" loading=\"lazy\" style=\"width:100%;height:650px;border:1px solid #ccc\"></iframe><figcaption>Interactive MapLibre map. Zoom, pan, toggle layers and click points to inspect them. Point data and viewer code are embedded. Saved basemaps work offline within their captured area; online basemap choices need internet. <a href=\"maps/{filename}\" target=\"_blank\" rel=\"noopener noreferrer\">Open full map</a></figcaption></figure>",escape(section.title()))))
}
