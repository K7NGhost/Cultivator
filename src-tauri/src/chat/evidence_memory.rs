//! Compact planning notes are hints; only original evidence can support answers.
use serde_json::{json, Value};
use std::collections::HashSet;

pub(super) fn notebook(proposed: &Value, sources: &[Value]) -> Value {
    let known: HashSet<_> = sources.iter().filter_map(|s| s["id"].as_str()).collect();
    let findings: Vec<_> = proposed["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(|f| {
            let ids: Vec<_> = f["sourceIds"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| known.contains(id))
                .take(4)
                .collect();
            if ids.is_empty() {
                return None;
            }
            Some(json!({"note":short(f["note"].as_str().unwrap_or(""),300),"sourceIds":ids}))
        })
        .collect();
    let questions: Vec<_> = proposed["openQuestions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(4)
        .map(|s| short(s, 200))
        .collect();
    json!({"objective":short(proposed["objective"].as_str().unwrap_or(""),300),"findings":findings,"openQuestions":questions})
}
pub(super) fn catalog(sources: &[Value], notes: &Value) -> Vec<Value> {
    let ids = note_ids(notes);
    let len = sources.len();
    sources.iter().enumerate().filter(|(i,s)| *i<4 || *i>=len.saturating_sub(12) || ids.contains(&s["id"].as_str().unwrap_or("").to_owned()))
        .map(|(_,s)|json!({"id":s["id"],"label":s["label"],"source":short(s["source"].as_str().unwrap_or(""),100),"artifactId":s["artifactId"],"excerpt":short(s["body"].as_str().unwrap_or(""),160)})).collect()
}
fn note_ids(notes: &Value) -> Vec<String> {
    notes["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|f| f["sourceIds"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
pub(super) fn select(sources: &[Value], ids: &[String]) -> Result<Vec<Value>, String> {
    let mut selected = Vec::new();
    for id in ids.iter().take(8) {
        let source = sources.iter().find(|s| s["id"] == *id).ok_or(
            "Unknown evidence ID. Select only IDs returned by tools or the evidence catalog.",
        )?;
        if !selected.iter().any(|s: &Value| s["id"] == *id) {
            selected.push(source.clone());
        }
    }
    Ok(selected)
}
pub(super) fn fallback(sources: &[Value], notes: &Value) -> Vec<Value> {
    let mut ids = note_ids(notes);
    ids.extend(
        sources
            .iter()
            .rev()
            .filter_map(|s| s["id"].as_str().map(str::to_owned)),
    );
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    select(sources, &ids).unwrap_or_default()
}
pub(super) fn store(sources: &mut Vec<Value>, mut source: Value, next_id: &mut usize) -> String {
    const IDENTITY: &[&str] = &[
        "source",
        "body",
        "chunk",
        "stage",
        "group",
        "artifactId",
        "recordId",
        "rowIndex",
        "kind",
        "datasourceId",
        "jobId",
        "imagePath",
        "imageSize",
        "imageModified",
    ];
    if let Some(existing) = sources
        .iter()
        .find(|existing| IDENTITY.iter().all(|key| existing[*key] == source[*key]))
    {
        return existing["id"].as_str().unwrap_or("").to_owned();
    }
    let id = format!("E{}", *next_id);
    *next_id += 1;
    source["id"] = json!(id);
    sources.push(source);
    id
}
pub(super) fn remember_retrieval(
    value: &mut Value,
    sources: &mut Vec<Value>,
    next_id: &mut usize,
) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(items) = value["data"]["sources"].as_array() {
        let mut remapped = Vec::new();
        for item in items {
            let mut item = item.clone();
            let id = store(sources, item.clone(), next_id);
            item["id"] = json!(id);
            ids.push(id);
            remapped.push(item);
        }
        value["data"]["sources"] = json!(remapped);
    }
    ids
}
fn short(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn ledger() -> Vec<Value> {
        (1..=30)
            .map(|n| json!({"id":format!("E{n}"),"source":"a","body":format!("record {n}")}))
            .collect()
    }
    #[test]
    fn old_findings_survive_trimming_and_can_be_selected_for_an_answer() {
        let ledger = ledger();
        let notes = notebook(
            &json!({"findings":[{"note":"early relevant finding","sourceIds":["E6","E999"]}],"openQuestions":["Which device?"]}),
            &ledger,
        );
        assert_eq!(notes["findings"][0]["sourceIds"], json!(["E6"]));
        assert!(catalog(&ledger, &notes).iter().any(|s| s["id"] == "E6"));
        assert_eq!(
            select(&ledger, &["E6".into()]).unwrap()[0]["body"],
            "record 6"
        );
        assert_eq!(fallback(&ledger, &notes)[0]["id"], "E6");
        assert!(select(&ledger, &["E999".into()]).is_err());
    }
    #[test]
    fn repeated_retrieval_responses_use_the_ledger_ids_instead_of_local_ids() {
        let mut ledger = vec![
            json!({"id":"E1","source":"other","body":"unrelated"}),
            json!({"id":"E12","source":"original","body":"record","chunk":0}),
        ];
        let mut response =
            json!({"data":{"sources":[{"id":"E1","source":"original","body":"record","chunk":0}]}});
        let ids = remember_retrieval(&mut response, &mut ledger, &mut 13);
        assert_eq!(ids, vec!["E12"]);
        assert_eq!(response["data"]["sources"][0]["id"], "E12");
        assert_eq!(ledger.len(), 2);
    }
    #[test]
    fn identical_text_from_distinct_original_records_is_not_merged() {
        let mut sources = vec![];
        let mut next = 1;
        for row in 0..2 {
            store(
                &mut sources,
                json!({"source":"same.db","body":"same text","artifactId":"artifact","rowIndex":row}),
                &mut next,
            );
        }
        assert_eq!(sources.len(), 2);
        assert_ne!(sources[0]["id"], sources[1]["id"]);
    }
    #[test]
    fn repeated_evidence_keeps_its_reference_instead_of_adding_copies() {
        let mut sources = vec![];
        let mut n = 1;
        let record = json!({"source":"a","body":"original","chunk":0});
        assert_eq!(store(&mut sources, record.clone(), &mut n), "E1");
        assert_eq!(store(&mut sources, record, &mut n), "E1");
        assert_eq!(sources.len(), 1);
    }
}
