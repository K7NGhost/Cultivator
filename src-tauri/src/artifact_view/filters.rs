//! Cache matching row identities, keeping full-artifact filtering out of WebView RAM.
use super::{current, Column, ViewRequest};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use std::{borrow::Cow, collections::BTreeSet};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Operator {
    Contains,
    NotContains,
    Equals,
    NotEquals,
    StartsWith,
    EndsWith,
    IsEmpty,
    IsNotEmpty,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnFilter {
    pub key: String,
    pub operator: Operator,
    #[serde(default)]
    pub value: String,
}
impl ColumnFilter {
    fn active(&self) -> bool {
        matches!(self.operator, Operator::IsEmpty | Operator::IsNotEmpty) || !self.value.is_empty()
    }
    fn matches(&self, value: &Value) -> bool {
        let text = cell_text(value).to_lowercase();
        match self.operator {
            Operator::Contains => text.contains(&self.value),
            Operator::NotContains => !text.contains(&self.value),
            Operator::Equals => text == self.value,
            Operator::NotEquals => text != self.value,
            Operator::StartsWith => text.starts_with(&self.value),
            Operator::EndsWith => text.ends_with(&self.value),
            Operator::IsEmpty => text.trim().is_empty(),
            Operator::IsNotEmpty => !text.trim().is_empty(),
        }
    }
}
fn cell_text(value: &Value) -> Cow<'_, str> {
    match value {
        Value::Null => Cow::Borrowed(""),
        Value::String(value) => Cow::Borrowed(value),
        value => Cow::Owned(value.to_string()),
    }
}
pub(super) fn active(request: &ViewRequest) -> bool {
    !request.query.trim().is_empty() || request.column_filters.iter().any(ColumnFilter::active)
}
pub(super) fn validate(request: &ViewRequest) -> Result<(), String> {
    if request.query.len() > 4096
        || request.column_filters.len() > 256
        || request
            .column_filters
            .iter()
            .any(|item| item.value.len() > 4096 || item.key.len() > 4096)
    {
        return Err("Keep artifact searches and filter values within 4096 UTF-8 bytes, with at most 256 column filters.".into());
    }
    Ok(())
}

/// A single bounded scan per filter change; paging and sorting reuse the matches.
pub(super) async fn ensure(
    cache: &SqlitePool,
    request: &ViewRequest,
    columns: &[Column],
    view_key: &str,
    generation: u64,
) -> Result<Option<(i64, i64)>, String> {
    validate(request)?;
    ensure_matches(
        cache,
        &request.query,
        &request.column_filters,
        columns,
        view_key,
        generation,
    )
    .await
}

/// Fills `view_matches` for a search and column filters; `None` when no filter is active.
pub(super) async fn ensure_matches(
    cache: &SqlitePool,
    query: &str,
    column_filters: &[ColumnFilter],
    columns: &[Column],
    view_key: &str,
    generation: u64,
) -> Result<Option<(i64, i64)>, String> {
    if query.len() > 4096
        || column_filters.len() > 256
        || column_filters
            .iter()
            .any(|item| item.value.len() > 4096 || item.key.len() > 4096)
    {
        return Err("Keep artifact searches and filter values within 4096 UTF-8 bytes, with at most 256 column filters.".into());
    }
    if query.trim().is_empty() && !column_filters.iter().any(ColumnFilter::active) {
        return Ok(None);
    }
    let mut filters: Vec<_> = column_filters
        .iter()
        .filter(|item| item.active())
        .cloned()
        .collect();
    let mut seen = BTreeSet::new();
    for filter in &mut filters {
        if !columns.iter().any(|column| column.key == filter.key) {
            return Err(format!("Unknown artifact column: {}", filter.key));
        }
        if !seen.insert(filter.key.clone()) {
            return Err("Use one filter per artifact column.".into());
        }
        filter.value = filter.value.to_lowercase();
    }
    filters.sort_by(|a, b| a.key.cmp(&b.key));
    let query = query.trim().to_lowercase();
    let signature = serde_json::to_vec(&("filters-v1", view_key, &query, &filters))
        .map_err(|e| e.to_string())?;
    let fingerprint = format!("{:x}", Sha256::digest(signature));
    let saved: Option<String> =
        sqlx::query_scalar("SELECT value FROM view_state WHERE key='filter_key'")
            .fetch_optional(cache)
            .await
            .map_err(|e| e.to_string())?;
    if saved.as_deref() == Some(&fingerprint) {
        let totals: String =
            sqlx::query_scalar("SELECT value FROM view_state WHERE key='filter_totals'")
                .fetch_one(cache)
                .await
                .map_err(|e| e.to_string())?;
        return serde_json::from_str(&totals)
            .map(Some)
            .map_err(|e| e.to_string());
    }
    let mut tx = cache.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM view_matches")
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let (mut total, mut occurrences, mut after) = (0i64, 0i64, -1i64);
    loop {
        current(generation)?;
        let rows = sqlx::query("SELECT row_key,ordinal,values_json,occurrences FROM view_rows WHERE ordinal>? ORDER BY ordinal LIMIT 64")
            .bind(after).fetch_all(&mut *tx).await.map_err(|e|e.to_string())?;
        if rows.is_empty() {
            break;
        }
        let mut matches = Vec::new();
        for row in rows {
            current(generation)?;
            after = row.get("ordinal");
            let values: Value =
                serde_json::from_str(row.get("values_json")).map_err(|e| e.to_string())?;
            if (!query.is_empty()
                && !columns.iter().any(|column| {
                    cell_text(&values[&column.key])
                        .to_lowercase()
                        .contains(&query)
                }))
                || !filters
                    .iter()
                    .all(|filter| filter.matches(&values[&filter.key]))
            {
                continue;
            }
            total += 1;
            occurrences += row.get::<i64, _>("occurrences");
            matches.push((row.get::<String, _>("row_key"), after));
        }
        if !matches.is_empty() {
            let mut insert = sqlx::QueryBuilder::new("INSERT INTO view_matches(row_key,ordinal) ");
            insert.push_values(matches, |mut row, (key, ordinal)| {
                row.push_bind(key).push_bind(ordinal);
            });
            insert
                .build()
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    current(generation)?;
    let totals = serde_json::to_string(&(total, occurrences)).map_err(|e| e.to_string())?;
    for (key, value) in [("filter_key", fingerprint), ("filter_totals", totals)] {
        sqlx::query("INSERT OR REPLACE INTO view_state(key,value) VALUES (?,?)")
            .bind(key)
            .bind(value)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(Some((total, occurrences)))
}
