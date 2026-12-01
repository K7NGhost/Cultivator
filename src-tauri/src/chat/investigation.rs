//! Durable investigation checkpoints and progress tracking.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::collections::HashSet;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct State {
    pub question: String,
    pub stage: Option<u8>,
    pub semantic: bool,
    pub case_id: Option<String>,
    pub transcript: Vec<Value>,
    pub sources: Vec<Value>,
    pub next_id: usize,
    pub progress: Progress,
    #[serde(default)]
    pub notebook: Value,
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Progress {
    calls: HashSet<String>,
    records: HashSet<String>,
    pub stagnant: usize,
}
impl Progress {
    pub fn attempt(&mut self, name: &str, args: &Value) -> bool {
        let mut args = args.clone();
        if let Some(query) = args["query"].as_str() {
            args["query"] = json!(query
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase());
        }
        self.calls.insert(digest(&json!([name, args])))
    }
    pub fn observe(&mut self, name: &str, value: &Value) -> bool {
        if name == "recall_evidence" {
            self.stagnant += 1;
            return false;
        }
        let data = &value["data"];
        let mut fresh = false;
        if name == "read_artifact" && data["text"].as_str().is_some_and(|s| !s.is_empty()) {
            fresh = self.records.insert(digest(&json!([
                data["artifactId"],
                data["offset"],
                data["text"]
            ])));
        }
        for field in ["hits", "sources", "items"] {
            if let Some(rows) = data[field].as_array() {
                for row in rows {
                    // Ignore ranking/similarity scores and response-local citation IDs.
                    let record = if field == "items" {
                        row["record"].clone()
                    } else {
                        json!([
                            row["source"],
                            row["group"],
                            row["recordId"],
                            row["artifactId"],
                            row["rowIndex"],
                            row["chunk"],
                            row["body"]
                        ])
                    };
                    fresh |= self.records.insert(digest(&record));
                }
            }
        }
        if name != "case_status" {
            self.stagnant = if fresh { 0 } else { self.stagnant + 1 };
        }
        fresh
    }
    pub fn failed(&mut self) {
        self.stagnant += 1;
    }
}
fn digest(value: &Value) -> String {
    format!("{:x}", Sha256::digest(value.to_string()))
}
pub(super) async fn load(pool: &SqlitePool, conversation: &str) -> Result<Option<State>, String> {
    let payload: Option<String> =
        sqlx::query_scalar("SELECT payload FROM investigations WHERE conversation_id=?")
            .bind(conversation)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    payload
        .map(|p| serde_json::from_str(&p).map_err(|e| e.to_string()))
        .transpose()
}
pub(super) async fn save(
    pool: &SqlitePool,
    conversation: &str,
    state: &State,
) -> Result<(), String> {
    sqlx::query("INSERT OR REPLACE INTO investigations VALUES (?,?)")
        .bind(conversation)
        .bind(serde_json::to_string(state).map_err(|e| e.to_string())?)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) async fn clear(pool: &SqlitePool, conversation: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM investigations WHERE conversation_id=?")
        .bind(conversation)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_ranked_hits_are_not_progress_but_new_pages_are() {
        let mut p = Progress::default();
        assert!(p.attempt("search_index", &json!({"query":"Phone   APP"})));
        assert!(!p.attempt("search_index", &json!({"query":" phone app "})));
        let mut response =
            json!({"data":{"hits":[{"source":"a","group":"r1","body":"evidence","score":1}]}});
        assert!(p.observe("search_index", &response));
        response["data"]["hits"][0]["score"] = json!(2);
        assert!(!p.observe("search_index", &response));
        assert_eq!(p.stagnant, 1);
        assert!(p.observe(
            "read_artifact",
            &json!({"data":{"artifactId":"r","offset":0,"text":"page"}})
        ));
        assert!(!p.observe(
            "read_artifact",
            &json!({"data":{"artifactId":"r","offset":0,"text":"page"}})
        ));
        assert!(p.observe(
            "read_artifact",
            &json!({"data":{"artifactId":"r","offset":4,"text":"next"}})
        ));
        assert_eq!(p.stagnant, 0);
    }
    #[test]
    fn ten_empty_or_failed_steps_require_reassessment_and_survive_serialization() {
        let mut state = State::default();
        state
            .progress
            .attempt("read_artifact", &json!({"artifactId":"a","offset":0}));
        for _ in 0..10 {
            state.progress.failed();
        }
        assert_eq!(state.progress.stagnant, 10);
        let mut restored: State =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert!(!restored
            .progress
            .attempt("read_artifact", &json!({"artifactId":"a","offset":0})));
        assert_eq!(restored.progress.stagnant, 10);
        assert!(restored.progress.observe(
            "search_index",
            &json!({"data":{"hits":[{"group":"new","body":"evidence"}]}})
        ));
        assert_eq!(restored.progress.stagnant, 0);
    }
    #[tokio::test]
    async fn checkpoints_survive_reopening_and_are_conversation_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("case.sqlite");
        std::fs::write(&db, []).unwrap();
        let pool = crate::chat::store::open(db.to_str().unwrap())
            .await
            .unwrap();
        let state = State {
            question: "original question".into(),
            next_id: 9,
            transcript: vec![json!({"call":"search"})],
            ..State::default()
        };
        save(&pool, "one", &state).await.unwrap();
        pool.close().await;
        let pool = crate::chat::store::open(db.to_str().unwrap())
            .await
            .unwrap();
        let restored = load(&pool, "one").await.unwrap().unwrap();
        assert_eq!(restored.question, "original question");
        assert_eq!(restored.next_id, 9);
        assert_eq!(restored.transcript.len(), 1);
        assert!(load(&pool, "two").await.unwrap().is_none());
        crate::chat::store::append(
            &pool,
            "one",
            "assistant",
            "Partial answer",
            json!([]),
            json!([]),
        )
        .await
        .unwrap();
        let messages = crate::chat::store::messages(&pool, "one").await.unwrap();
        assert_eq!(messages.last().unwrap()["canContinue"], true);
        clear(&pool, "one").await.unwrap();
        assert!(load(&pool, "one").await.unwrap().is_none());
    }
}
