use super::{
    data::Context,
    html::{escape, Cell, HtmlReport},
    types::{MediaClassificationOption, ReportRequest, ReportSection},
};
use futures_util::TryStreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqliteConnection};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::Path,
};

/// Project VIC categories, matching the Media page.
const VIC: [(i64, &str, &str); 5] = [
    (0, "Non-pertinent", "#84cc16"),
    (1, "CAM (Child Abuse Material)", "#ef4444"),
    (2, "Child Exploitative / Age Difficult", "#eab308"),
    (3, "CGI / Animation (Child Exploitative)", "#a855f7"),
    (4, "Comparison Images (Non-pertinent)", "#3b82f6"),
];

/// Formats a browser can show inline. Anything else (HEIC, video, SVG) is linked, not previewed.
const PREVIEWABLE: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "avif", "ico"];

pub const MEDIA_FOLDER: &str = "media";

struct Category {
    value: i64,
    label: String,
    color: String,
}

impl Category {
    fn title(&self) -> String {
        if self.value <= 4 {
            format!("{} · {}", self.value, self.label)
        } else {
            self.label.clone()
        }
    }
}

async fn categories(
    conn: &mut SqliteConnection,
    context: &Context,
) -> Result<Vec<Category>, String> {
    let mut list: Vec<Category> = VIC
        .iter()
        .map(|(value, label, color)| Category {
            value: *value,
            label: (*label).into(),
            color: (*color).into(),
        })
        .collect();
    if context.tables.contains("media_custom_classifications") {
        let rows = sqlx::query(
            "SELECT id+4 AS value,name,color FROM media_custom_classifications ORDER BY id",
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| e.to_string())?;
        list.extend(rows.into_iter().map(|row| Category {
            value: row.get("value"),
            label: row.get("name"),
            color: row.get("color"),
        }));
    }
    Ok(list)
}

/// Every classification with its number of classified files, for the report dialog.
pub async fn classification_options(
    conn: &mut SqliteConnection,
    context: &Context,
) -> Result<Vec<MediaClassificationOption>, String> {
    let counts: HashMap<i64, i64> = if context.tables.contains("media_classifications") {
        sqlx::query(
            "SELECT category,COUNT(*) AS count FROM media_classifications GROUP BY category",
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|row| (row.get("category"), row.get("count")))
        .collect()
    } else {
        HashMap::new()
    };
    Ok(categories(conn, context)
        .await?
        .into_iter()
        .map(|category| MediaClassificationOption {
            count: counts.get(&category.value).copied().unwrap_or(0) as u64,
            value: category.value,
            label: category.label,
            color: category.color,
        })
        .collect())
}

struct Item {
    path: String,
    category: i64,
    classified_at: String,
    datasource_id: String,
    name: String,
    media_type: String,
    payload: Value,
}

fn normalize(path: &str) -> String {
    let mut path = path.replace('\\', "/");
    while path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    if cfg!(windows) {
        path = path.to_lowercase();
    }
    path
}

fn under(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{root}/"))
}

/// Datasources' imported paths, for media classified in File View (not in the gallery).
async fn datasource_roots(
    conn: &mut SqliteConnection,
    context: &Context,
    request: &ReportRequest,
) -> Result<Vec<(String, String)>, String> {
    let mut roots = Vec::new();
    for source in context
        .datasources
        .iter()
        .filter(|source| request.datasource_ids.contains(&source.id))
    {
        roots.push((source.id.clone(), normalize(&source.path)));
        if context.tables.contains("data_source_paths") {
            let paths = sqlx::query_scalar::<_, String>(
                "SELECT path FROM data_source_paths WHERE data_source_id=?",
            )
            .bind(&source.id)
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| e.to_string())?;
            roots.extend(
                paths
                    .iter()
                    .map(|path| (source.id.clone(), normalize(path))),
            );
        }
    }
    Ok(roots)
}

async fn items(
    conn: &mut SqliteConnection,
    context: &Context,
    request: &ReportRequest,
    selected: &[i64],
) -> Result<Vec<Item>, String> {
    let roots = datasource_roots(conn, context, request).await?;
    let gallery = context.tables.contains("media_gallery_items");
    let sql = if gallery {
        "SELECT m.path,m.category,m.updated_at,g.datasource_id,g.name,g.media_type,g.payload
         FROM media_classifications m LEFT JOIN media_gallery_items g ON g.path=m.path
         WHERE m.category IN (SELECT value FROM json_each(?)) ORDER BY m.category,m.path,g.datasource_id"
    } else {
        "SELECT m.path,m.category,m.updated_at,NULL AS datasource_id,NULL AS name,NULL AS media_type,NULL AS payload
         FROM media_classifications m
         WHERE m.category IN (SELECT value FROM json_each(?)) ORDER BY m.category,m.path"
    };
    let mut rows = sqlx::query(sql)
        .bind(serde_json::to_string(selected).map_err(|e| e.to_string())?)
        .fetch(&mut *conn);
    let mut items: Vec<Item> = Vec::new();
    while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
        let path: String = row.get("path");
        let gallery_source: Option<String> = row.try_get("datasource_id").ok().flatten();
        // Media classified in File View has no gallery row; attribute it by imported path.
        // Classified media is always reported, even when no datasource can be attributed.
        let datasource_id = gallery_source
            .filter(|id| request.datasource_ids.contains(id))
            .or_else(|| {
                let normalized = normalize(&path);
                roots
                    .iter()
                    .find(|(_, root)| under(&normalized, root))
                    .map(|(id, _)| id.clone())
            })
            .unwrap_or_default();
        if items.last().is_some_and(|item| item.path == path) {
            continue;
        }
        let payload = row
            .try_get::<Option<String>, _>("payload")
            .ok()
            .flatten()
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|e| format!("Invalid saved media metadata: {e}"))?
            .unwrap_or(Value::Null);
        let name = row
            .try_get::<Option<String>, _>("name")
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                Path::new(&path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone())
            });
        items.push(Item {
            category: row.get("category"),
            classified_at: row.get("updated_at"),
            media_type: row
                .try_get::<Option<String>, _>("media_type")
                .ok()
                .flatten()
                .unwrap_or_default(),
            datasource_id,
            name,
            payload,
            path,
        });
    }
    Ok(items)
}

/// A file name safe to use unencoded in an href: ASCII letters, digits, `.`, `-` and `_`.
fn safe_name(number: usize, name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = clean.trim_start_matches('.');
    clean = if trimmed.is_empty() {
        "file".into()
    } else {
        trimmed.into()
    };
    if clean.len() > 100 {
        let extension = Path::new(&clean)
            .extension()
            .map(|ext| ext.to_string_lossy().into_owned())
            .filter(|ext| ext.len() <= 10);
        clean.truncate(90);
        if let Some(extension) = extension {
            clean = format!("{clean}.{extension}");
        }
    }
    format!("{number:04}-{clean}")
}

fn copy_with_hash(source: &Path, destination: &Path) -> io::Result<(u64, String)> {
    let mut input = fs::File::open(source)?;
    let mut output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut size = 0;
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        output.write_all(&buffer[..count])?;
        size += count as u64;
    }
    output.sync_all()?;
    Ok((size, format!("{:x}", digest.finalize())))
}

enum Export {
    Copied {
        href: String,
        size: u64,
        sha256: String,
    },
    Missing(String),
}

fn export(item: &Item, number: usize, folder: &Path) -> Export {
    // Media extracted from archives is read from its extracted copy, not the archive path.
    let candidates = [
        item.payload.get("mediaPath").and_then(Value::as_str),
        Some(item.path.as_str()),
    ];
    let Some(source) = candidates
        .into_iter()
        .flatten()
        .filter(|path| !path.is_empty())
        .map(Path::new)
        .find(|path| path.is_file())
    else {
        return Export::Missing("Source file not available; not exported".into());
    };
    if let Err(error) = fs::create_dir_all(folder) {
        return Export::Missing(format!("Not exported: {error}"));
    }
    let file = safe_name(number, &item.name);
    match copy_with_hash(source, &folder.join(&file)) {
        Ok((size, sha256)) => Export::Copied {
            href: format!("{MEDIA_FOLDER}/{file}"),
            size,
            sha256,
        },
        Err(error) => Export::Missing(format!("Not exported: {error}")),
    }
}

fn stored_hashes(payload: &Value) -> String {
    payload
        .get("metadata")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|field| {
            let label = field.get("label")?.as_str()?;
            let lower = label.to_lowercase();
            if !(lower.contains("hash") || lower.contains("sha") || lower.contains("md5")) {
                return None;
            }
            let value = match field.get("value")? {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            Some(format!("{label}: {value}"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn size_text(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB ({bytes} bytes)", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB ({bytes} bytes)", bytes as f64 / 1_048_576.0),
    }
}

fn link(href: &str, text: &str) -> String {
    format!(
        "<a href=\"{}\" target=\"_blank\" rel=\"noopener\">{}</a>",
        escape(href),
        escape(text)
    )
}

pub async fn write<W: Write>(
    conn: &mut SqliteConnection,
    output: &mut HtmlReport<W>,
    context: &Context,
    request: &ReportRequest,
    report_dir: &Path,
) -> Result<u64, String> {
    let categories = categories(conn, context).await?;
    let selected: Vec<&Category> = categories
        .iter()
        .filter(|category| request.media_categories.contains(&category.value))
        .collect();
    let values: Vec<i64> = selected.iter().map(|category| category.value).collect();
    let items = if context.tables.contains("media_classifications") && !values.is_empty() {
        items(conn, context, request, &values).await?
    } else {
        vec![]
    };
    output.start_section(ReportSection::Media)?;
    output.note(&format!(
        "Classifications: {}. Exported copies are saved in the report's {MEDIA_FOLDER} folder.",
        selected
            .iter()
            .map(|category| category.title())
            .collect::<Vec<_>>()
            .join(", ")
    ))?;
    let groups: Vec<(&Category, Vec<&Item>)> = selected
        .iter()
        .map(|category| {
            (
                *category,
                items
                    .iter()
                    .filter(|item| item.category == category.value)
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, items)| !items.is_empty())
        .collect();
    let contents: Vec<(String, u64)> = groups
        .iter()
        .map(|(category, items)| (category.title(), items.len() as u64))
        .collect();
    output.group_contents(
        "media",
        "Media tables",
        "No media has the selected classifications.",
        &contents,
    )?;
    let folder = report_dir.join(MEDIA_FOLDER);
    let labels = [
        "No.",
        "Preview",
        "File name",
        "Datasource",
        "Source path",
        "Exported copy",
        "Type",
        "Size",
        "Dimensions",
        "Classified",
        "SHA-256 (exported copy)",
        "Stored hashes",
    ];
    let mut number = 0;
    for (index, (category, items)) in groups.iter().enumerate() {
        output.group_heading(
            "media",
            index + 1,
            &category.title(),
            &[
                ("Classification", category.label.clone()),
                ("Category value", category.value.to_string()),
            ],
            items.len() as u64,
        )?;
        output.table(&labels)?;
        for (row, item) in items.iter().enumerate() {
            number += 1;
            let exported = export(item, number, &folder);
            let extension = Path::new(&item.name)
                .extension()
                .map(|ext| ext.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let (preview, copy, sha256, copied_size) = match &exported {
                Export::Copied { href, size, sha256 } => {
                    let preview = if PREVIEWABLE.contains(&extension.as_str()) {
                        format!(
                            "<a href=\"{0}\" target=\"_blank\" rel=\"noopener\"><img class=\"thumb\" src=\"{0}\" alt=\"{1}\" loading=\"lazy\"></a>",
                            escape(href),
                            escape(&item.name)
                        )
                    } else {
                        link(href, "Open file")
                    };
                    let file = href
                        .trim_start_matches(&format!("{MEDIA_FOLDER}/"))
                        .to_owned();
                    (
                        Cell::Markup(preview),
                        Cell::Markup(link(href, &file)),
                        sha256.clone(),
                        Some(*size),
                    )
                }
                Export::Missing(reason) => (
                    Cell::Text(reason.clone()),
                    Cell::Text("—".into()),
                    "—".into(),
                    None,
                ),
            };
            let format = item
                .payload
                .get("format")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| extension.to_uppercase());
            let kind = [item.media_type.as_str(), format.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let size = item
                .payload
                .get("size")
                .and_then(Value::as_u64)
                .or(copied_size)
                .map(size_text)
                .unwrap_or_else(|| "—".into());
            let dimensions = match (
                item.payload.get("width").and_then(Value::as_u64),
                item.payload.get("height").and_then(Value::as_u64),
            ) {
                (Some(width), Some(height)) => format!("{width} × {height}"),
                _ => "—".into(),
            };
            let hashes = stored_hashes(&item.payload);
            output.cells(&[
                Cell::Text((row + 1).to_string()),
                preview,
                Cell::Text(item.name.clone()),
                Cell::Text(source_name(context, &item.datasource_id)),
                Cell::Text(item.path.clone()),
                copy,
                Cell::Text(if kind.is_empty() { "—".into() } else { kind }),
                Cell::Text(size),
                Cell::Text(dimensions),
                Cell::Text(item.classified_at.clone()),
                Cell::Text(sha256),
                Cell::Text(if hashes.is_empty() {
                    "—".into()
                } else {
                    hashes
                }),
            ])?;
        }
        output.end_table(items.len() as u64, labels.len())?;
        output.end_artifact()?;
    }
    output.finish_section(number as u64)?;
    Ok(number as u64)
}

fn source_name(context: &Context, id: &str) -> String {
    if id.is_empty() {
        return "Not linked to a datasource".into();
    }
    context
        .datasources
        .iter()
        .find(|source| source.id == id)
        .map(|source| source.name.clone())
        .unwrap_or_else(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_names_are_href_safe_and_numbered() {
        assert_eq!(safe_name(1, "photo 1.JPG"), "0001-photo_1.JPG");
        assert_eq!(
            safe_name(12, "../../evil\"<x>.png"),
            "0012-_.._evil__x_.png"
        );
        assert_eq!(safe_name(3, "...."), "0003-file");
        let long = format!("{}.jpeg", "a".repeat(300));
        let name = safe_name(4, &long);
        assert!(name.len() < 110 && name.ends_with(".jpeg"));
    }

    #[test]
    fn datasource_roots_match_whole_path_segments() {
        assert!(under(
            &normalize("/evidence/phone/a.jpg"),
            &normalize("/evidence/phone/")
        ));
        assert!(!under(
            &normalize("/evidence/phone2/a.jpg"),
            &normalize("/evidence/phone")
        ));
    }
}
