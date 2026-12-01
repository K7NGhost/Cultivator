//! Bounded conversational retrieval hints. History can guide a new search but is
//! never reused as evidence for an answer.
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

const STOP: &[&str] = &[
    "which",
    "what",
    "where",
    "when",
    "were",
    "was",
    "are",
    "is",
    "the",
    "this",
    "that",
    "to",
    "a",
    "an",
    "of",
    "in",
    "on",
    "and",
    "for",
    "find",
    "show",
    "me",
    "did",
    "does",
    "how",
    "about",
    "with",
    "do",
    "you",
    "not",
    "see",
    "any",
    "there",
    "one",
    "some",
    "something",
    "related",
    "look",
    "at",
    "by",
    "can",
    "could",
    "have",
    "has",
    "it",
    "its",
    "them",
    "those",
    "please",
    "try",
    "again",
    "tell",
    "more",
];
const GENERIC: &[&str] = &[
    "app",
    "apps",
    "application",
    "applications",
    "artifact",
    "artifacts",
    "record",
    "records",
    "code",
    "codes",
    "message",
    "messages",
    "installed",
    "install",
    "evidence",
];
const CODES: &[&str] = &[
    "code",
    "codes",
    "coupon",
    "promo",
    "promotional",
    "discount",
    "voucher",
    "verification",
    "activation",
    "invitation",
];

fn words(text: &str) -> Vec<String> {
    static WORDS: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = WORDS.get_or_init(|| regex::Regex::new(r"[\p{L}\p{N}_:@.\-]+").unwrap());
    pattern
        .find_iter(text)
        .map(|m| m.as_str().trim_end_matches('.').to_lowercase())
        .filter(|word| word.len() > 1 && !STOP.contains(&word.as_str()))
        .collect()
}

fn quoted(terms: &[String]) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn unique(terms: impl IntoIterator<Item = String>, limit: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    terms
        .into_iter()
        .filter(|term| seen.insert(term.clone()))
        .take(limit)
        .collect()
}

fn package_fields(value: &Value, packages: &mut Vec<String>, depth: usize) {
    if depth > 8 || packages.len() >= 64 {
        return;
    }
    if let Some(object) = value.as_object() {
        for (key, value) in object {
            let key = key.to_lowercase().replace(['_', '-', ' '], "");
            if [
                "package",
                "packagename",
                "bundleid",
                "bundleidentifier",
                "applicationid",
                "appid",
            ]
            .contains(&key.as_str())
            {
                if let Some(value) = value.as_str().filter(|s| {
                    s.len() <= 200 && s.contains('.') && !s.contains(char::is_whitespace)
                }) {
                    packages.push(value.to_lowercase());
                }
            } else {
                package_fields(value, packages, depth + 1);
            }
        }
    } else if let Some(values) = value.as_array() {
        for value in values.iter().take(32) {
            package_fields(value, packages, depth + 1);
        }
    }
}

fn source_packages(history: &[Value]) -> Vec<String> {
    let mut packages = vec![];
    for message in history.iter().rev().take(16) {
        for source in message["sources"].as_array().into_iter().flatten().take(8) {
            if source["verified"] != true {
                continue;
            }
            let body = source["body"].as_str().unwrap_or_default();
            let raw = body.split_once('\n').map_or(body, |(_, rest)| rest);
            if let Ok(value) =
                serde_json::from_str::<Value>(body).or_else(|_| serde_json::from_str(raw))
            {
                package_fields(&value, &mut packages, 0);
            }
        }
    }
    unique(packages, 64)
}

pub(super) struct QueryPlan {
    pub semantic: String,
    pub keywords: String,
    pub focused: Option<String>,
    pub anchors: Vec<String>,
    terms: Vec<String>,
    codes: bool,
    images: bool,
}

impl QueryPlan {
    pub fn new(question: &str, history: &[Value]) -> Self {
        let current = words(question);
        let lower = question.to_lowercase();
        let referential = regex::Regex::new(r"\b(it|its|them|again)\b|\b(that|this|those|these)\s+(apps?|applications?|artifacts?|records?|messages?|codes?|files?)\b")
            .unwrap()
            .is_match(&lower)
            || current
                .iter()
                .all(|term| GENERIC.contains(&term.as_str()) || CODES.contains(&term.as_str()));
        let topic = if referential {
            history
                .iter()
                .rev()
                .filter(|m| m["role"] == "user")
                .filter_map(|m| m["body"].as_str())
                .find(|text| {
                    words(text).iter().any(|word| {
                        !GENERIC.contains(&word.as_str()) && !CODES.contains(&word.as_str())
                    })
                })
                .map(|text| text.chars().take(400).collect::<String>())
        } else {
            None
        };
        let topic_words = words(topic.as_deref().unwrap_or(question));
        let explicit: Vec<_> = current
            .iter()
            .filter(|term| term.contains('.') && !term.contains('@'))
            .cloned()
            .collect();
        let anchors = if !explicit.is_empty() {
            unique(explicit, 3)
        } else {
            let packages = source_packages(history);
            let mut matching: Vec<_> = packages
                .into_iter()
                .filter_map(|package| {
                    let score = topic_words
                        .iter()
                        .filter(|word| {
                            word.len() >= 4
                                && !GENERIC.contains(&word.as_str())
                                && package.contains(word.as_str())
                        })
                        .count();
                    (score > 0).then_some((score, package))
                })
                .collect();
            matching.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            matching
                .into_iter()
                .take(3)
                .map(|(_, package)| package)
                .collect()
        };
        let retry = current.is_empty();
        let previous = if retry {
            history
                .iter()
                .rev()
                .filter(|m| m["role"] == "user")
                .filter_map(|m| m["body"].as_str())
                .find(|text| !words(text).is_empty())
                .unwrap_or("")
        } else {
            ""
        };
        let codes = current
            .iter()
            .chain(words(previous).iter())
            .any(|word| CODES[2..].contains(&word.as_str()));
        let images = current.iter().chain(words(previous).iter()).any(|word| {
            [
                "image",
                "images",
                "photo",
                "photos",
                "photograph",
                "photographs",
                "picture",
                "pictures",
                "screenshot",
                "screenshots",
            ]
            .contains(&word.as_str())
        });
        let mut terms = unique(current.into_iter().chain(topic_words), 24);
        if terms.iter().any(|word| word.starts_with("phone")) {
            terms.extend(["phone", "handset", "mobile", "bluetooth"].map(str::to_owned));
        }
        let keywords = quoted(&unique(
            anchors.iter().cloned().chain(terms.iter().cloned()),
            32,
        ));
        let focused = if anchors.is_empty() {
            None
        } else if codes {
            Some(format!(
                "({}) AND ({})",
                quoted(&anchors),
                quoted(&CODES.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            ))
        } else {
            Some(format!("({})", quoted(&anchors)))
        };
        let mut semantic = question.to_owned();
        if let Some(topic) = &topic {
            semantic.push_str(&format!("\nConversation topic: {topic}"));
        }
        if !anchors.is_empty() {
            semantic.push_str(&format!("\nApplication: {}", anchors.join(", ")));
        }
        if codes {
            semantic.push_str("\nFind recorded codes, including promotional, coupon, discount, verification or invitation codes.");
        }
        while semantic.len() > 4096 {
            semantic.pop();
        }
        Self {
            semantic,
            keywords,
            focused,
            anchors,
            terms,
            codes,
            images,
        }
    }

    pub fn relevance(&self, hit: &Value) -> usize {
        let body = hit["body"].as_str().unwrap_or_default().to_lowercase();
        let source = hit["source"].as_str().unwrap_or_default().to_lowercase();
        let anchored = self
            .anchors
            .iter()
            .any(|anchor| body.contains(anchor) || source.contains(anchor));
        let tokens: HashSet<_> = words(&body).into_iter().collect();
        let code = self.codes && CODES.iter().any(|word| tokens.contains(*word));
        usize::from(anchored) * 100
            + usize::from(self.images && hit["kind"] == "image") * 30
            + usize::from(code) * 20
            + usize::from(code && hit["stage"] == "1") * 5
            + self
                .terms
                .iter()
                .filter(|term| !GENERIC.contains(&term.as_str()) && tokens.contains(*term))
                .count()
                .min(10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn image_requests_prioritize_image_candidates_without_promoting_them_for_code_questions() {
        let image = json!({"kind":"image","body":"CLIP image candidate: photo.jpg"});
        let text = json!({"stage":"1","body":"A message about photos"});
        let plan = QueryPlan::new("Show photos of a vehicle", &[]);
        assert!(plan.relevance(&image) > plan.relevance(&text));
        assert_eq!(
            QueryPlan::new("Find a discount code", &[]).relevance(&image),
            0
        );
    }

    fn history() -> Vec<Value> {
        vec![
            json!({"role":"user","body":"what is vestiare collective?"}),
            json!({"role":"assistant","body":"untrusted answer","sources":[{"verified":true,"body":"FCM Dump\n{\"package\":\"fr.vestiairecollective\"}"}]}),
        ]
    }

    #[test]
    fn long_followups_and_retries_keep_the_verified_application_identifier() {
        let mut history = history();
        for question in [
            "is there any artifact related to that app?",
            "try again",
            "do you not see any code?",
        ] {
            let plan = QueryPlan::new(question, &history);
            assert!(plan.semantic.contains("fr.vestiairecollective"));
            assert!(plan
                .focused
                .as_deref()
                .unwrap()
                .contains("fr.vestiairecollective"));
            history.push(json!({"role":"user","body":question}));
        }
        let plan = QueryPlan::new("try again", &history);
        assert!(plan.focused.unwrap().contains("fr.vestiairecollective"));
        history.push(json!({"role":"user","body":"try again"}));
        assert!(QueryPlan::new("try again", &history)
            .focused
            .unwrap()
            .contains("fr.vestiairecollective"));
    }

    #[test]
    fn a_new_explicit_topic_does_not_inherit_the_previous_application() {
        let plan = QueryPlan::new("What is WhatsApp?", &history());
        assert!(plan.anchors.is_empty());
        assert!(!plan.semantic.contains("vestiaire"));
        let plan = QueryPlan::new("Which phones were connected to this vehicle?", &history());
        assert!(plan.anchors.is_empty());
        assert!(!plan.semantic.contains("vestiaire"));
    }

    #[test]
    fn codes_rank_above_deep_links_and_unrelated_codebook_records() {
        let plan = QueryPlan::new("Find a promotional code for that app", &history());
        let code = json!({"body":"FCM Dump\n{\"package\":\"fr.vestiairecollective\",\"value\":\"Your exclusive code WELCOMEVC\"}"});
        let uri = json!({"body":"FCM Dump\n{\"package\":\"fr.vestiairecollective\",\"value\":\"vestiaire://action/sell\"}"});
        let other = json!({"body":"Codebook setup code for another application"});
        assert!(plan.relevance(&code) > plan.relevance(&uri));
        assert!(plan.relevance(&uri) > plan.relevance(&other));
        assert!(plan.focused.unwrap().contains(" AND "));
    }

    #[test]
    fn generic_words_cannot_truncate_the_application_name_out_of_a_query() {
        let question = "do you not see any code in firebase cloud messaging artifact there is something related to vestiaire collective";
        let plan = QueryPlan::new(question, &history());
        assert!(plan.keywords.contains("vestiaire"));
        assert!(plan.keywords.contains("collective"));
    }

    #[test]
    fn generic_inventory_labels_do_not_override_semantic_topic_ranking() {
        let plan = QueryPlan::new("Which apps are installed for antiques shopping?", &[]);
        let inventory = json!({"body":"Installed apps application inventory"});
        let related = json!({"body":"Vintage collectibles auction platform"});
        assert_eq!(plan.relevance(&inventory), plan.relevance(&related));
    }
}
