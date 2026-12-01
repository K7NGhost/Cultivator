use super::{
    artifact_values,
    data::{self, Context},
    html::HtmlReport,
    types::{ArtifactTagOption, ReportRequest, ReportSection},
};
use crate::artifact_view::{table_columns, tags::fingerprint, Column};
use futures_util::TryStreamExt;
use serde_json::Value;
use sqlx::{Row, SqliteConnection};
use std::{collections::HashMap, io::Write};

// Presentation/configuration metadata is not an artifact's data table. Source
// references and raw values remain available as readable fields when present.
const HIDDEN: &[&str] = &[
    "kind",
    "category",
    "icon",
    "parser",
    "group",
    "deduplication",
    "provenance",
    "table",
];

struct Group {
    name: String,
    datasource_id: String,
    plugin_id: String,
    path: String,
    is_table: bool,
    columns: Vec<Column>,
    ids: Vec<String>,
}

struct TaggedRow {
    artifact: usize,
    entry_index: i64,
    value: Value,
    tags: Vec<String>,
}

fn available(context: &Context) -> bool {
    ["plugin_results", "plugin_jobs", "artifact_row_tags"]
        .iter()
        .all(|table| context.tables.contains(*table))
}

/// Tag names with their tagged-row counts in the latest completed runs, for the report dialog.
pub async fn tag_options(
    conn: &mut SqliteConnection,
    context: &Context,
) -> Result<Vec<ArtifactTagOption>, String> {
    if !available(context) {
        return Ok(vec![]);
    }
    let sql = format!(
        "{} SELECT MIN(t.tag_name) AS name,
            COUNT(DISTINCT t.artifact_id||char(31)||t.entry_index||char(31)||t.fingerprint) AS count
         FROM artifact_row_tags t WHERE t.artifact_id IN (SELECT r.id {} 1=1)
         GROUP BY t.tag_name COLLATE NOCASE ORDER BY t.tag_name COLLATE NOCASE",
        data::LATEST,
        data::ARTIFACTS
    );
    Ok(sqlx::query(&sql)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|row| ArtifactTagOption {
            name: row.get("name"),
            count: row.get::<i64, _>("count") as u64,
        })
        .collect())
}

const HEADERS: &str = r#"SELECT r.id,r.datasource_id,r.plugin_id,r.file_path,r.result_kind,r.label,
    COALESCE(json_type(r.payload,'$.table.rows')='array',0) AS is_table,
    json_object('table',json_object('name',json_extract(r.payload,'$.table.name'),'columns',json_extract(r.payload,'$.table.columns')),
        'parser',json_object('artifact',json_object('name',json_extract(r.payload,'$.parser.artifact.name'),'object_columns',json_extract(r.payload,'$.parser.artifact.object_columns')))) AS metadata
    "#;

async fn groups(
    conn: &mut SqliteConnection,
    request: &ReportRequest,
) -> Result<Vec<Group>, String> {
    let mut query = data::scoped(
        format!("{} {HEADERS} {}", data::LATEST, data::ARTIFACTS),
        "r.datasource_id",
        &request.datasource_ids,
    );
    query.push(" AND r.id IN (SELECT t.artifact_id FROM artifact_row_tags t WHERE t.tag_name IN (");
    let mut names = query.separated(",");
    for tag in &request.artifact_tags {
        names.push_bind(tag.clone());
    }
    names.push_unseparated("))");
    query.push(" ORDER BY r.datasource_id,r.plugin_id,r.result_kind,r.file_path,r.id");
    let mut rows = query.build().fetch(&mut *conn);
    let mut groups = Vec::<Group>::new();
    let mut indexes = HashMap::new();
    while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
        let metadata: Value =
            serde_json::from_str(row.get("metadata")).map_err(|e| e.to_string())?;
        let is_table: bool = row.get("is_table");
        let kind: String = row.get("result_kind");
        let name = metadata
            .pointer("/table/name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                metadata
                    .pointer("/parser/artifact/name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
            })
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if is_table {
                    row.get("label")
                } else {
                    artifact_values::label(&kind)
                }
            });
        let datasource_id: String = row.get("datasource_id");
        let plugin_id: String = row.get("plugin_id");
        let path: String = row.get("file_path");
        let key = (
            datasource_id.clone(),
            plugin_id.clone(),
            path.clone(),
            kind,
            name.clone(),
            is_table,
        );
        let index = *indexes.entry(key).or_insert_with(|| {
            groups.push(Group {
                name,
                datasource_id,
                plugin_id,
                path,
                is_table,
                columns: vec![],
                ids: vec![],
            });
            groups.len() - 1
        });
        let group = &mut groups[index];
        for column in table_columns(&metadata) {
            if !group
                .columns
                .iter()
                .any(|existing| existing.key == column.key)
            {
                group.columns.push(column);
            }
        }
        group.ids.push(row.get("id"));
    }
    Ok(groups)
}

/// Tagged rows of a group whose saved values still match the tagged fingerprint.
async fn tagged_rows(
    conn: &mut SqliteConnection,
    group: &Group,
    tags: &[String],
) -> Result<Vec<TaggedRow>, String> {
    let ids = serde_json::to_string(&group.ids).map_err(|e| e.to_string())?;
    let names = serde_json::to_string(tags).map_err(|e| e.to_string())?;
    let mut rows = sqlx::query(
        r#"SELECT t.artifact_id,t.entry_index,t.fingerprint,group_concat(t.tag_name,char(10)) AS tags,
            CASE WHEN json_type(a.payload,'$.table.rows')='array' THEN
                (SELECT CASE WHEN j.type IN ('object','array') THEN j.value WHEN j.type='true' THEN 'true'
                    WHEN j.type='false' THEN 'false' ELSE json_quote(j.value) END
                 FROM json_each(a.payload,'$.table.rows') j WHERE j.key=t.entry_index)
            WHEN t.entry_index=0 THEN a.payload END AS record
        FROM artifact_row_tags t JOIN plugin_results a ON a.id=t.artifact_id
        WHERE t.artifact_id IN (SELECT value FROM json_each(?))
        GROUP BY t.artifact_id,t.entry_index,t.fingerprint
        HAVING SUM(t.tag_name IN (SELECT value FROM json_each(?)))>0"#,
    )
    .bind(ids)
    .bind(names)
    .fetch(&mut *conn);
    let mut result = Vec::new();
    while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
        let Some(record) = row.try_get::<Option<&str>, _>("record").ok().flatten() else {
            continue;
        };
        let value: Value =
            serde_json::from_str(record).map_err(|e| format!("Invalid saved artifact: {e}"))?;
        // A re-run can replace the row at a tagged index; never report a row that was not tagged.
        if fingerprint(&value) != row.get::<String, _>("fingerprint") {
            continue;
        }
        let artifact_id: String = row.get("artifact_id");
        let mut tags: Vec<String> = row
            .get::<String, _>("tags")
            .split('\n')
            .map(str::to_owned)
            .collect();
        tags.sort_by_key(|tag| tag.to_lowercase());
        result.push(TaggedRow {
            artifact: group
                .ids
                .iter()
                .position(|id| *id == artifact_id)
                .unwrap_or(0),
            entry_index: row.get("entry_index"),
            value,
            tags,
        });
    }
    result.sort_by_key(|row| (row.artifact, row.entry_index));
    Ok(result)
}

pub async fn write<W: Write>(
    conn: &mut SqliteConnection,
    output: &mut HtmlReport<W>,
    context: &Context,
    request: &ReportRequest,
) -> Result<u64, String> {
    let mut tables = Vec::new();
    if available(context) && !request.artifact_tags.is_empty() {
        for mut group in groups(conn, request).await? {
            let rows = tagged_rows(conn, &group, &request.artifact_tags).await?;
            if rows.is_empty() {
                continue;
            }
            // Discover undeclared fields from the reported rows only, so a plugin's
            // incomplete column list never drops a tagged value from the report.
            for row in &rows {
                if let Value::Object(fields) = &row.value {
                    for key in fields.keys() {
                        if (group.is_table || !HIDDEN.contains(&key.as_str()))
                            && !group.columns.iter().any(|column| column.key == *key)
                        {
                            group.columns.push(Column {
                                label: artifact_values::label(key),
                                key: key.clone(),
                                format: None,
                                timestamp_unit: None,
                            });
                        }
                    }
                }
            }
            tables.push((group, rows));
        }
    }
    output.start_section(ReportSection::Artifacts)?;
    output.note(&format!(
        "Rows tagged with: {}",
        request.artifact_tags.join(", ")
    ))?;
    let contents = tables
        .iter()
        .map(|(group, rows)| {
            let source = source_name(context, &group.datasource_id);
            (format!("{} · {}", group.name, source), rows.len() as u64)
        })
        .collect::<Vec<_>>();
    output.group_contents(
        "artifact",
        "Artifact tables",
        "No artifact rows have the selected tags.",
        &contents,
    )?;
    let mut total = 0;
    for (index, (group, rows)) in tables.iter().enumerate() {
        output.group_heading(
            "artifact",
            index + 1,
            &group.name,
            &[
                ("Datasource", source_name(context, &group.datasource_id)),
                ("Parser", group.plugin_id.clone()),
                ("Source", group.path.clone()),
            ],
            rows.len() as u64,
        )?;
        let mut labels = vec!["No."];
        labels.extend(group.columns.iter().map(|column| column.label.as_str()));
        labels.push("Tags");
        output.table(&labels)?;
        for (number, row) in rows.iter().enumerate() {
            let mut cells = vec![(number + 1).to_string()];
            cells.extend(group.columns.iter().map(|column| {
                artifact_values::cell(row.value.get(&column.key).unwrap_or(&Value::Null), column)
            }));
            cells.push(row.tags.join("\n"));
            output.row(&cells)?;
        }
        output.end_table(rows.len() as u64, labels.len())?;
        output.end_artifact()?;
        total += rows.len() as u64;
    }
    output.finish_section(total)?;
    Ok(total)
}

fn source_name(context: &Context, id: &str) -> String {
    context
        .datasources
        .iter()
        .find(|source| source.id == id)
        .map(|source| source.name.clone())
        .unwrap_or_else(|| id.into())
}
