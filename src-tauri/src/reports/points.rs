use super::{data::Context, html::HtmlReport, types::*};
use futures_util::TryStreamExt;
use serde_json::Value;
use sqlx::{Row, SqliteConnection};
use std::io::Write;

pub async fn catalog(
    conn: &mut SqliteConnection,
    context: &Context,
) -> Result<Vec<MapSelectionOption>, String> {
    if !context.tables.contains("map_point_selections") {
        return Ok(vec![]);
    }
    let rows = sqlx::query("SELECT id,name,kind,COALESCE((SELECT SUM(json_array_length(layer.value,'$.collection.features')) FROM json_each(payload,'$.layers') layer),0) AS points FROM map_point_selections ORDER BY created_at DESC,id")
        .fetch_all(conn).await.map_err(|e|e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|row| MapSelectionOption {
            id: row.get("id"),
            name: row.get("name"),
            kind: row.get("kind"),
            points: row.get::<i64, _>("points").max(0) as u64,
        })
        .collect())
}

pub(super) fn coordinates(feature: &Value) -> Result<(f64, f64), String> {
    let p = &feature["geometry"]["coordinates"];
    let lon = p[0].as_f64().ok_or("Invalid saved longitude")?;
    let lat = p[1].as_f64().ok_or("Invalid saved latitude")?;
    if feature["geometry"]["type"] != "Point"
        || !lon.is_finite()
        || !lat.is_finite()
        || lon.abs() > 180.0
        || lat.abs() > 90.0
    {
        return Err("Invalid saved point geometry".into());
    }
    Ok((lon, lat))
}

/// Offline WGS84 overview, built solely from validated numeric coordinates.
fn overview(features: &[Value], prefix: &str) -> Result<String, String> {
    let points = features
        .iter()
        .map(coordinates)
        .collect::<Result<Vec<_>, _>>()?;
    if points.is_empty() {
        return Ok(String::new());
    }
    let min_lon = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let max_lon = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let min_lat = points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_lat = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    // Equal angular scale preserves context; longitude scale is corrected at the midpoint latitude.
    let cosine = ((min_lat + max_lat) / 2.0).to_radians().cos().max(0.01);
    let span_x = ((max_lon - min_lon) * cosine).max(0.00001);
    let span_y = (max_lat - min_lat).max(0.00001);
    let scale = (640.0 / span_x).min(280.0 / span_y);
    let mut svg=format!("<figure class=\"report-map\">{}<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 720 360\" tabindex=\"0\" role=\"group\" aria-label=\"Interactive saved point map\"><path d=\"M40 20V320H690 M40 170H690 M365 20V320\" fill=\"none\" stroke=\"#aaa\"/>", super::map_viewer::controls());
    for (index, (lon, lat)) in points.into_iter().enumerate() {
        let x = 365.0 + (lon - (min_lon + max_lon) / 2.0) * cosine * scale;
        let y = 170.0 - (lat - (min_lat + max_lat) / 2.0) * scale;
        svg.push_str(&super::map_viewer::point(x, y, index, lon, lat, prefix));
    }
    svg.push_str(&format!("<text x=\"45\" y=\"345\" font-size=\"11\">Longitude {min_lon:.7} to {max_lon:.7}; latitude {min_lat:.7} to {max_lat:.7}</text></svg>{}<figcaption>WGS84 coordinate overview. North is up; no basemap. Exact coordinates and source references are in the table.</figcaption></figure>",super::map_viewer::details()));
    Ok(svg)
}

pub async fn write<W: Write>(
    conn: &mut SqliteConnection,
    output: &mut HtmlReport<W>,
    context: &Context,
    request: &ReportRequest,
    section: ReportSection,
    report_dir: &std::path::Path,
) -> Result<u64, String> {
    output.start_section(section)?;
    let interactive = if request.include_map
        && !request.interactive_maps.is_empty()
        && context.tables.contains("map_point_selections")
    {
        super::interactive_maps::write(conn, request, section, report_dir).await?
    } else {
        None
    };
    if let Some(markup) = &interactive {
        output.graphic(markup)?;
    }
    let mut total = 0;
    let mut group = 0;
    if context.tables.contains("map_point_selections") {
        let kind = if section == ReportSection::DronePoints {
            "drone"
        } else {
            "map"
        };
        let mut rows=sqlx::query("SELECT id,name,created_at,payload FROM map_point_selections WHERE kind=? ORDER BY created_at,id").bind(kind).fetch(conn);
        while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
            let id: String = row.get("id");
            if !request.map_selection_ids.is_empty() && !request.map_selection_ids.contains(&id) {
                continue;
            }
            let raw: String = row.get("payload");
            if raw.len() > 64 * 1024 * 1024 {
                return Err("Saved point selection exceeds report size limit".into());
            }
            let payload: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            let layers = payload["layers"]
                .as_array()
                .ok_or("Invalid saved point selection")?;
            for layer in layers {
                let features = layer["collection"]["features"]
                    .as_array()
                    .ok_or("Invalid saved point collection")?;
                if features.is_empty() {
                    continue;
                }
                if features.len() > 100_000 {
                    return Err("Too many points in saved selection".into());
                }
                group += 1;
                output.group_heading(
                    section.id(),
                    group,
                    &row.get::<String, _>("name"),
                    &[
                        ("Selection ID", id.clone()),
                        ("Saved", row.get("created_at")),
                        ("Source", layer["filePath"].as_str().unwrap_or("").into()),
                        (
                            "Layer / flight",
                            layer["label"].as_str().unwrap_or("").into(),
                        ),
                        (
                            "Datasource ID",
                            layer["datasourceId"].as_str().unwrap_or("").into(),
                        ),
                        (
                            "Timezone",
                            payload["timeZone"].as_str().unwrap_or("UTC").into(),
                        ),
                        (
                            "Saved filter",
                            super::artifact_values::text(&payload["dates"]),
                        ),
                    ],
                    features.len() as u64,
                )?;
                if request.include_map && interactive.is_none() {
                    if request.include_satellite {
                        output.graphic(&super::satellite::write(
                            request,
                            &id,
                            layer["id"].as_str().ok_or("Saved layer has no ID")?,
                            &raw,
                            report_dir,
                            features,
                            &format!("{}-{group}", section.id()),
                        )?)?;
                    } else {
                        output
                            .graphic(&overview(features, &format!("{}-{group}", section.id()))?)?;
                    }
                }
                output.table(&[
                    "Point",
                    "Latitude",
                    "Longitude",
                    "Altitude",
                    "Timestamp (UTC / recorded)",
                    "Recorded point details and source references",
                ])?;
                for (index, feature) in features.iter().enumerate() {
                    let (lon, lat) = coordinates(feature)?;
                    let mut properties = feature["properties"].clone();
                    if let Some(object) = properties.as_object_mut() {
                        object.remove("cultivatorPointKey");
                    }
                    output.identified_row(
                        Some(&format!("{}-{group}-point-{}", section.id(), index + 1)),
                        &[
                            (index + 1).to_string(),
                            format!("{lat:.7}"),
                            format!("{lon:.7}"),
                            feature["geometry"]["coordinates"][2]
                                .as_f64()
                                .or_else(|| feature["properties"]["altitude"].as_f64())
                                .map(|v| v.to_string())
                                .unwrap_or_default(),
                            {
                                let raw = properties["timestamp"]
                                    .as_str()
                                    .or_else(|| properties["gpsUtc"].as_str())
                                    .or_else(|| properties["time"].as_str())
                                    .unwrap_or("");
                                chrono::DateTime::parse_from_rfc3339(raw)
                                    .map(|time| time.with_timezone(&chrono::Utc).to_rfc3339())
                                    .unwrap_or_else(|_| raw.to_owned())
                            },
                            super::artifact_values::text(&properties),
                        ],
                    )?;
                    total += 1;
                }
                output.end_table(features.len() as u64, 6)?;
                output.end_artifact()?;
            }
        }
    }
    if total == 0 {
        output.note("No saved points in the selected scope.")?;
    }
    output.finish_section(total)?;
    Ok(total)
}
