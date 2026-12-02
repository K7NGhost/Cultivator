//! Bounded local tool loop; shares the MCP services without an HTTP dependency.
use super::{evidence_memory, generation, ChatRequest};
use crate::mcp::{tools::CaseTools, Config};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio_util::sync::CancellationToken;

fn scoped_arguments(name: &str, mut args: Value, request: &ChatRequest) -> Result<Value, String> {
    let object = args
        .as_object_mut()
        .ok_or("Tool arguments must be an object")?;
    if ["list_discovery_candidates","get_evidence_coverage","get_discovery_candidate","list_unparsed_files","profile_file","sample_database_records","read_file_bytes","create_hypothesis","search_files","inspect_file","read_file","extract_file_strings","inspect_database","sample_database_table","propose_discovery_candidate","request_filesystem_index"].contains(&name) && request.stage.is_some() {return Err("Discovery research requires the All evidence scope".into());}
    if matches!(name, "list_artifacts" | "read_artifact") && request.stage.is_some_and(|s| s != 1) {
        return Err("Artifact tools are outside the selected evidence scope".into());
    }
    if matches!(
        name,
        "search_index" | "search_semantic" | "retrieve_evidence"
    ) {
        if let Some(stage) = request.stage {
            object.insert("stage".into(), json!(stage));
        }
        if name == "retrieve_evidence" {
            object.insert("semantic".into(), json!(request.semantic));
        }
        if name != "retrieve_evidence" {
            object.insert("limit".into(), json!(8));
        }
    }
    Ok(args)
}

pub(super) async fn investigate(
    root: &Path,
    request: &ChatRequest,
    history: &[Value],
    cancelled: Arc<AtomicBool>,
    emit: &impl Fn(Value),
    resume: Option<super::investigation::State>,
) -> Result<(Vec<Value>, Vec<String>, Option<super::investigation::State>), String> {
    let tools = CaseTools::new(
        Config {
            allow_semantic: request.semantic,
            ..Config::default()
        },
        CancellationToken::new(),
    );
    let mut definitions = serde_json::to_value(tools.definitions()).map_err(|e| e.to_string())?;
    definitions.as_array_mut().ok_or("Tool definitions unavailable")?.push(json!({"name":"recall_evidence","description":"Recall original evidence snapshots gathered earlier in this investigation by their stable E IDs. Use the notebook/catalog to choose IDs; notes are hints, not proof. This reads the saved snapshots without repeating searches.","inputSchema":{"type":"object","properties":{"sourceIds":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":2}},"required":["sourceIds"],"additionalProperties":false}}));
    let resuming = resume.is_some();
    let mut state = resume.unwrap_or_else(|| super::investigation::State {
        question: request.question.clone(),
        stage: request.stage,
        semantic: request.semantic,
        next_id: 1,
        ..Default::default()
    });
    // Refresh the epoch-bound case ID before trusting a saved checkpoint.
    let current = tools
        .execute("case_status", json!({}), CancellationToken::new())
        .await?;
    if resuming && state.case_id.as_deref() != current["caseId"].as_str() {
        return Err("The active case changed since this investigation paused. Ask the question again to verify evidence against the current case.".into());
    }
    state.case_id = current["caseId"].as_str().map(str::to_owned);
    let mut transcript = std::mem::take(&mut state.transcript);
    let mut sources = std::mem::take(&mut state.sources);
    let mut next_id = state.next_id;
    let mut warnings = Vec::new();
    let mut paused = true;
    let mut selected_sources = None;
    let investigation_started = std::time::Instant::now();
    for step in 0..request.max_tool_calls {
        if investigation_started.elapsed()>std::time::Duration::from_secs(600){warnings.push("Investigation paused at the ten-minute budget; continue to resume its saved evidence and leads.".into());break;}
        if transcript.len() > 16 {
            transcript.drain(1..transcript.len() - 15);
        }
        super::ensure_case(&request.database)?;
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        emit(
            json!({"phase":format!("Qwen investigating: step {} of {}", step + 1, request.max_tool_calls)}),
        );
        let payload = json!({"mode":"plan","question":request.question,"notebook":state.notebook,"evidenceCatalog":evidence_memory::catalog(&sources,&state.notebook),"history":history.iter().rev().take(4).collect::<Vec<_>>(),"tools":definitions,"transcript":transcript,"stagnantCalls":state.progress.stagnant,"remainingCalls":request.max_tool_calls-step,"scope":request.stage});
        let root = root.to_owned();
        let flag = cancelled.clone();
        let output = tauri::async_runtime::spawn_blocking(move || {
            generation::generate(&root, payload, &|| flag.load(Ordering::Relaxed), |_| {})
        })
        .await
        .map_err(|e| e.to_string())?;
        let decision: Value =
            match output.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())) {
                Ok(value) => value,
                Err(error) => {
                    warnings.push(format!("Investigation stopped: {error}"));
                    break;
                }
            };
        let name = decision["tool"].as_str().unwrap_or("");
        if decision["notebook"].is_object() {
            state.notebook = evidence_memory::notebook(&decision["notebook"], &sources);
        }
        if name == "answer" {
            let ids: Vec<String> = decision["sourceIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            let assessment = decision["assessment"].as_str().unwrap_or("");
            let selection = evidence_memory::select(&sources, &ids);
            if !assessment.trim().is_empty()
                && (!sources.is_empty() || state.progress.stagnant > 0)
                && (sources.is_empty() || !ids.is_empty())
                && selection.is_ok()
            {
                selected_sources = selection.ok();
                paused = false;
                break;
            }
            transcript.push(json!({"call":decision,"response":{"error":"Before finishing, assess which parts of the question are supported or unresolved and select valid sourceIds from the evidence catalog. Search or browse at least once. Use recall_evidence to inspect earlier findings."}}));
            state.progress.failed();
            continue;
        }
        if state.progress.stagnant >= 10
            && decision["lead"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
        {
            warnings.push("Investigation paused after ten calls without new evidence. Qwen did not identify a concrete new lead.".into());
            break;
        }
        let args = match scoped_arguments(name, decision["arguments"].clone(), request) {
            Ok(args) => args,
            Err(error) => {
                state.progress.failed();
                transcript.push(json!({"call":decision,"response":{"error":error}}));
                continue;
            }
        };
        if name != "recall_evidence" && !state.progress.attempt(name, &args) {
            state.progress.failed();
            transcript.push(json!({"call":decision,"response":{"error":"This identical call was already attempted. Choose a new query, artifact page, or finish with limitations."}}));
            continue;
        }
        let token = CancellationToken::new();
        let call = async {
            if transcript.is_empty() && !resuming && name != "case_status" {
                return Err("Call case_status first".into());
            }
            if name == "recall_evidence" {
                let ids: Vec<_> = args["sourceIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                if ids.is_empty() || ids.len() > 2 {
                    return Err("Recall requires one or two sourceIds".into());
                }
                return Ok(json!({"data":{"sources":evidence_memory::select(&sources,&ids)?}}));
            }
            tools.execute(name, args, token.clone()).await
        };
        emit(json!({"phase":format!("Qwen calling {name}")}));
        let result = tokio::select! {
            result = call => result,
            _ = async { while !cancelled.load(Ordering::Relaxed) { tokio::time::sleep(std::time::Duration::from_millis(100)).await; } } => {
                token.cancel(); break;
            }
        };
        super::ensure_case(&request.database)?;
        let record = match result {
            Ok(mut value) => {
                let mut evidence_ids = Vec::new();
                // Keep page offsets aligned with exactly what Qwen can inspect.
                if name == "read_artifact" {
                    if let Some(text) = value["data"]["text"].as_str() {
                        let page: String = text.chars().take(3000).collect();
                        let offset = value["data"]["offset"].as_u64().unwrap_or(0);
                        value["data"]["nextOffset"] = json!(offset + page.chars().count() as u64);
                        value["data"]["text"] = json!(page);
                    }
                }
                let fresh = state.progress.observe(name, &value);
                if name == "retrieve_evidence" {
                    evidence_ids =
                        evidence_memory::remember_retrieval(&mut value, &mut sources, &mut next_id);
                    if let Some(items) = value["data"]["warnings"].as_array() {
                        warnings.extend(items.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                    }
                } else if name != "case_status" && fresh {
                    let body = bounded_result(&value, 6000);
                    let source = json!({"id":format!("E{next_id}"),"source":value["data"]["sourcePath"].as_str().unwrap_or(&request.database),"label":name,"group":format!("tool-{next_id}"),"recordId":decision["arguments"]["artifactId"],"stage":"tool","chunk":0,"body":body,"methods":[name],"artifactId":decision["arguments"]["artifactId"]});
                    evidence_ids.push(evidence_memory::store(&mut sources, source, &mut next_id));
                }
                json!({"result":bounded_result(&value, 7000),"sourceIds":evidence_ids})
            }
            Err(error) => {
                state.progress.failed();
                json!({"error":error})
            }
        };
        transcript.push(json!({"call":decision,"response":record}));
        if transcript.len() > 16 {
            transcript.remove(1);
        }
        emit(json!({"sources":evidence_memory::fallback(&sources,&state.notebook)}));
        if sources.len() >= 1024 {
            warnings.push(
                "Investigation paused at its evidence-memory budget. Findings have been preserved."
                    .into(),
            );
            break;
        }
    }
    if paused && !cancelled.load(Ordering::Relaxed) && warnings.is_empty() {
        warnings.push(format!("Investigation paused at its {}-call safety ceiling. Continue investigating to follow remaining leads.", request.max_tool_calls));
    }
    state.transcript = transcript;
    state.sources = sources;
    state.next_id = next_id;
    let final_sources = selected_sources
        .unwrap_or_else(|| evidence_memory::fallback(&state.sources, &state.notebook));
    Ok((final_sources, warnings, paused.then_some(state)))
}

fn bounded_result(value: &Value, limit: usize) -> String {
    let text = value.to_string();
    if text.chars().count() <= limit {
        return text;
    }
    format!(
        "{}\n[Tool result truncated; use a narrower query or continue with pagination.]",
        text.chars().take(limit).collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_calls_cannot_escape_composer_scope() {
        let request: ChatRequest = serde_json::from_value(
            json!({"database":"case","requestId":"r","question":"q","stage":2,"semantic":false}),
        )
        .unwrap();
        assert!(scoped_arguments("read_artifact", json!({}), &request).is_err());
        assert!(scoped_arguments("read_file",json!({"path":"/source"}),&request).is_err());
        let args = scoped_arguments(
            "retrieve_evidence",
            json!({"stage":1,"semantic":true}),
            &request,
        )
        .unwrap();
        assert_eq!(args["stage"], 2);
        assert_eq!(args["semantic"], false);
    }
    #[test]
    fn truncation_preserves_unicode_and_reports_partial_results() {
        let text = bounded_result(&json!("é".repeat(20)), 5);
        assert!(text.contains("truncated"));
        assert_eq!(bounded_result(&json!({"n":1}), 100), "{\"n\":1}");
    }
}
