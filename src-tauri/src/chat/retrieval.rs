use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;

pub(super) fn fuse(lists: &[(String, Vec<Value>)]) -> Vec<Value> {
    let mut candidates: HashMap<String, (f64, Value, Vec<String>)> = HashMap::new();
    for (method, rows) in lists {
        for (rank, row) in rows.iter().enumerate() {
            let key = format!("{}:{}", row["source"], row["body"]);
            let entry = candidates
                .entry(key)
                .or_insert_with(|| (0.0, row.clone(), vec![]));
            if !entry.2.contains(method) {
                entry.0 += 1.0 / (60.0 + rank as f64);
                entry.2.push(method.clone());
            }
        }
    }
    let mut rows: Vec<_> = candidates.into_values().collect();
    rows.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1["group"].to_string().cmp(&b.1["group"].to_string()))
    });
    rows.into_iter()
        // Keep each bounded search's candidates until query-aware reranking;
        // truncating here can discard the focused match before it is scored.
        .take(320)
        .map(|(_, mut row, methods)| {
            row["methods"] = json!(methods);
            row
        })
        .collect()
}

async fn verify(pool: &sqlx::SqlitePool, hit: &mut Value) -> Result<bool, String> {
    if hit["kind"] == "image" {
        return super::images::verify(pool, hit).await;
    }
    if hit["stage"] != "1" {
        return Ok(true);
    }
    let group = hit["recordId"]
        .as_str()
        .or_else(|| hit["group"].as_str())
        .unwrap_or_default();
    let Some(raw) = group.strip_prefix("1:") else {
        return Ok(false);
    };
    let mut possibilities = vec![(raw.to_owned(), None)];
    if let Some((id, row)) = raw.rsplit_once(':') {
        if let Ok(row) = row.parse::<u64>() {
            possibilities.push((id.into(), Some(row)));
        }
    }
    for (id, ordinal) in possibilities {
        let row=sqlx::query("SELECT r.file_path,r.label FROM plugin_results r WHERE r.id=? AND r.job_id IN (SELECT id FROM (SELECT id,ROW_NUMBER() OVER(PARTITION BY datasource_id,plugin_id ORDER BY started_at DESC,id DESC) n FROM plugin_jobs WHERE status='complete') WHERE n=1)")
            .bind(&id).fetch_optional(pool).await.map_err(|e|e.to_string())?;
        if let Some(row) = row {
            if hit["source"].as_str() != Some(row.get::<String, _>("file_path").as_str()) {
                return Ok(false);
            }
            hit["artifactId"] = json!(id);
            hit["rowIndex"] = json!(ordinal);
            hit["label"] = json!(row.get::<String, _>("label"));
            hit["verified"] = json!(true);
            // Read the exact source row for small parser results. Large tables
            // retain their indexed excerpt rather than loading whole payloads.
            let path = ordinal.map(|row| format!("$.table.rows[{row}]"));
            let body:Option<String>=sqlx::query_scalar("SELECT CASE WHEN length(CAST(payload AS BLOB))<=1048576 THEN CASE WHEN ? IS NULL THEN payload WHEN json_valid(payload) THEN CAST(json_extract(payload,?) AS TEXT) END END FROM plugin_results WHERE id=?")
                .bind(&path).bind(&path).bind(&id).fetch_one(pool).await.map_err(|e|e.to_string())?;
            if let Some(body) = body.filter(|body| body.chars().count() <= 2000) {
                hit["body"] = json!(format!(
                    "{}\n{body}",
                    hit["label"].as_str().unwrap_or("Artifact")
                ));
                if let Some(methods) = hit["methods"].as_array_mut() {
                    if !methods.iter().any(|method| method == "SQLite") {
                        methods.push(json!("SQLite"));
                    }
                }
            }
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) async fn retrieve(
    database: &str,
    question: &str,
    history: &[Value],
    stage: Option<u8>,
    semantic: bool,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(Vec<Value>, Vec<String>), String> {
    let mut lists = vec![];
    let mut warnings = vec![];
    let plan = super::query::QueryPlan::new(question, history);
    let searches = plan
        .focused
        .iter()
        .map(|query| ("Focused Tantivy", query))
        .chain(std::iter::once(("Tantivy", &plan.keywords)));
    for (method, keyword) in searches.filter(|(_, query)| !query.is_empty()) {
        if stage == Some(3) {
            continue;
        }
        let request = crate::indexing::search::SearchRequest {
            database: database.into(),
            query: keyword.clone(),
            stage,
            offset: 0,
            limit: 64,
        };
        match crate::indexing::search::search_case_index(request).await {
            Ok(page) => {
                let data = serde_json::to_value(page).map_err(|e| e.to_string())?;
                if data["ready"] == false {
                    warnings.push("Keyword index is not ready. Index the case in Settings.".into());
                }
                lists.push((
                    method.into(),
                    data["hits"].as_array().cloned().unwrap_or_default(),
                ));
            }
            Err(error) => warnings.push(format!("Keyword retrieval unavailable: {error}")),
        }
    }
    if semantic && stage != Some(3) {
        let request = crate::indexing::search::SearchRequest {
            database: database.into(),
            query: plan.semantic.clone(),
            stage,
            offset: 0,
            limit: 64,
        };
        match crate::indexing::vectors::search_with_cancel(request, Some(cancelled.clone())).await {
            Ok(data) => lists.push((
                "LanceDB".into(),
                data["hits"].as_array().cloned().unwrap_or_default(),
            )),
            Err(error) => warnings.push(format!(
                "Semantic retrieval unavailable; keyword results only: {error}"
            )),
        }
    }
    if (semantic && stage.is_none()) || stage == Some(3) {
        match crate::indexing::images::search(database, &plan.semantic, cancelled).await {
            Ok((hits, notes)) => {
                warnings.extend(notes);
                for model in crate::indexing::images::MODELS {
                    let rows: Vec<_> = hits
                        .iter()
                        .filter(|hit| hit["modelId"] == model)
                        .cloned()
                        .collect();
                    if !rows.is_empty() {
                        lists.push((format!("CLIP {model}"), rows));
                    }
                }
                if stage == Some(3) && hits.is_empty() {
                    warnings.push("No current image vectors found. Run CLIP media classification or index existing images in Options.".into());
                }
            }
            Err(error) => warnings.push(format!("Image retrieval unavailable: {error}")),
        }
    }
    let pool = crate::plugins::open_case_database(database).await?;
    // Exact quoted result IDs use SQLite's primary-key lookup, not a table scan
    // or SQL generated by the language model.
    let quoted = regex::Regex::new(r#""([^"\n]{1,256})""#).unwrap();
    let mut exact = vec![];
    for capture in quoted.captures_iter(question).take(4) {
        let row = sqlx::query("SELECT id,file_path,label FROM plugin_results WHERE id=?")
            .bind(&capture[1])
            .fetch_optional(&pool)
            .await;
        if let Ok(Some(row)) = row {
            exact.push(json!({"group":format!("1:{}",row.get::<String,_>("id")),"stage":"1","source":row.get::<String,_>("file_path"),"body":row.get::<String,_>("label"),"chunk":0}));
        }
    }
    if stage.is_none_or(|s| s == 1) {
        lists.push(("SQLite".into(), exact));
    }
    let mut sources = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut candidates = fuse(&lists);
    // Preserve reciprocal-rank ordering on ties, while exact application and
    // question-intent matches outrank generic records about unrelated apps.
    candidates.sort_by_cached_key(|hit| std::cmp::Reverse(plan.relevance(hit)));
    for mut hit in candidates {
        match verify(&pool, &mut hit).await {
            Ok(true) => {
                if !seen.insert(format!("{}:{}", hit["source"], hit["body"])) {
                    continue;
                }
                hit["id"] = json!(format!("E{}", sources.len() + 1));
                sources.push(hit);
            }
            Ok(false) => warnings.push(
                "An outdated artifact reference was excluded. Refresh the case index.".into(),
            ),
            Err(error) => {
                warnings.push(format!("SQLite provenance could not be verified: {error}"));
            }
        }
        if sources.len() >= 8 {
            break;
        }
    }
    pool.close().await;
    warnings.sort();
    warnings.dedup();
    Ok((sources, warnings))
}

pub(super) fn cited_answer(answer: &str, sources: &[Value]) -> bool {
    let references = regex::Regex::new(r"\[(E[0-9]+(?:\s*[,;]\s*E[0-9]+)*)\]").unwrap();
    let identifiers = regex::Regex::new(r"E[0-9]+").unwrap();
    let mut found = false;
    for capture in references.captures_iter(answer) {
        found = true;
        for id in identifiers.find_iter(&capture[1]) {
            if !sources.iter().any(|s| s["id"] == id.as_str()) {
                return false;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plans_and_fuses_without_losing_provenance() {
        assert!(super::super::query::QueryPlan::new(
            "Which phones were connected to this vehicle?",
            &[]
        )
        .keywords
        .contains("bluetooth"));
        let a = json!({"source":"/a","body":"pairing","group":"1:id:0"});
        let b = json!({"source":"/b","body":"other","group":"2:b"});
        let rows = fuse(&[
            ("Tantivy".into(), vec![a.clone(), b]),
            ("LanceDB".into(), vec![a]),
        ]);
        assert_eq!(rows[0]["group"], "1:id:0");
        assert_eq!(rows[0]["methods"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn rejects_missing_and_unknown_citations() {
        let sources = vec![json!({"id":"E1"})];
        assert!(cited_answer("A paired phone [E1].", &sources));
        assert!(!cited_answer("A paired phone [E2].", &sources));
        assert!(!cited_answer("An unsupported claim.", &sources));
        let sources = vec![json!({"id":"E1"}), json!({"id":"E2"})];
        assert!(cited_answer("Related records [E1, E2].", &sources));
        assert!(!cited_answer("Related records [E1, E9].", &sources));
    }
    #[tokio::test]
    async fn exact_sqlite_lookup_rejects_stale_sources_and_preserves_row_identity() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE plugin_jobs(id TEXT,datasource_id TEXT,plugin_id TEXT,started_at TEXT,status TEXT); CREATE TABLE plugin_results(id TEXT,job_id TEXT,file_path TEXT,label TEXT,payload TEXT); INSERT INTO plugin_jobs VALUES ('new','s','p','2026','complete'),('old','s','p','2025','complete'); INSERT INTO plugin_results VALUES ('current','new','/messages.db','Messages','{\"table\":{\"rows\":[{\"sender\":\"Alice\",\"message\":\"Paired phone\"}]}}'),('stale','old','/messages.db','Old','{}');").execute(&pool).await.unwrap();
        let mut hit = json!({"group":"1:current:0","stage":"1","source":"/messages.db","body":"excerpt","methods":["Tantivy"]});
        assert!(verify(&pool, &mut hit).await.unwrap());
        assert_eq!(hit["artifactId"], "current");
        assert_eq!(hit["rowIndex"], 0);
        assert!(hit["body"].as_str().unwrap().contains("Alice"));
        hit["source"] = json!("/wrong.db");
        assert!(!verify(&pool, &mut hit).await.unwrap());
        hit["source"] = json!("/messages.db");
        hit["group"] = json!("1:stale");
        assert!(!verify(&pool, &mut hit).await.unwrap());
        pool.close().await;
    }

    #[tokio::test]
    #[ignore = "requires an existing case, index and local replay history"]
    async fn replay_existing_case_retrieval() {
        let database = std::env::var("CULTIVATOR_CHAT_REPLAY_CASE").unwrap();
        let history: Vec<Value> = serde_json::from_slice(
            &std::fs::read(std::env::var("CULTIVATOR_CHAT_REPLAY_HISTORY").unwrap()).unwrap(),
        )
        .unwrap();
        let question = std::env::var("CULTIVATOR_CHAT_REPLAY_QUESTION").unwrap();
        let plan = super::super::query::QueryPlan::new(&question, &history);
        let (sources, warnings) = retrieve(
            &database,
            &question,
            &history,
            None,
            false,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert!(!sources.is_empty(), "No sources: {warnings:?}");
        if let Ok(expected) = std::env::var("CULTIVATOR_CHAT_REPLAY_EXPECT") {
            assert!(
                sources.iter().any(|source| source["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(&expected))),
                "Expected record was not selected: {warnings:?}"
            );
        }
        if let Ok(output) = std::env::var("CULTIVATOR_CHAT_REPLAY_OUTPUT") {
            std::fs::write(
                output,
                serde_json::to_vec_pretty(&json!({
                    "question":question,"history":history,"semantic":plan.semantic,
                    "focused":plan.focused,"sources":sources,"warnings":warnings
                }))
                .unwrap(),
            )
            .unwrap();
        }
    }
}
