use super::*;

#[derive(Clone, Copy)]
enum Outcome {
    Complete,
    Failed,
    Error,
    Panic,
}

async fn run(
    selections: &[(&str, Outcome)],
    cancelled: Option<&str>,
) -> (Vec<PluginJobRecord>, Vec<(String, String)>) {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    ensure_plugin_tables(&pool).await.unwrap();
    let manager = JobManager::new();
    let control = manager
        .register(
            "run",
            Arc::new(AtomicBool::new(false)),
            "case.sqlite".into(),
            "source".into(),
        )
        .unwrap();
    let mut capacity = manager.reserve(selections.len()).unwrap();
    let mut admission = HashMap::new();
    let mut jobs = Vec::new();
    let outcomes: HashMap<String, Outcome> = selections
        .iter()
        .map(|(id, outcome)| (id.to_string(), *outcome))
        .collect();
    for (id, _) in selections {
        sqlx::query("INSERT INTO plugin_jobs(id, case_id, datasource_id, plugin_id, status, started_at, run_id, owner_session) VALUES ($1, 'case', 'source', $1, 'queued', 'time', 'run', $2)")
            .bind(id).bind(session_id()).execute(&pool).await.unwrap();
        manager.register_job("run", id, &control);
        admission.insert(id.to_string(), capacity.split(1).unwrap());
        jobs.push(load_plugin_job(&pool, id).await.unwrap());
    }
    drop(capacity);
    if let Some(id) = cancelled {
        assert!(manager.cancel_job(id));
    }
    let admission = Mutex::new(admission);
    let events = Arc::new(Mutex::new(Vec::new()));
    let worker_events = events.clone();
    let worker_pool = pool.clone();
    tokio::time::timeout(
        Duration::from_secs(10),
        execute(
            Context {
                manager: &manager,
                pool: &pool,
                control: &control,
                priority: 0,
                admission: &admission,
            },
            jobs,
            move |job| {
                let pool = worker_pool.clone();
                let events = worker_events.clone();
                let outcome = outcomes[&job.id];
                async move {
                    events
                        .lock()
                        .unwrap()
                        .push(("started".to_string(), job.id.clone()));
                    assert!(job_persistence::start_job(&pool, &job.id).await?);
                    // Let sibling workers advance before the stage can be considered finished.
                    tokio::task::yield_now().await;
                    match outcome {
                        Outcome::Complete => set_status(&pool, &job.id, "complete", None).await,
                        Outcome::Failed => {
                            set_status(&pool, &job.id, "failed", Some("Plugin parser failed")).await
                        }
                        Outcome::Error => Err("Plugin worker returned an error".into()),
                        Outcome::Panic => panic!("Plugin worker panicked"),
                    }
                }
            },
            |job| {
                events
                    .lock()
                    .unwrap()
                    .push((job.status.clone(), job.id.clone()))
            },
        ),
    )
    .await
    .expect("all selected jobs must finish")
    .unwrap();
    let mut results = Vec::new();
    for (id, _) in selections {
        results.push(load_plugin_job(&pool, id).await.unwrap());
    }
    assert!(!control.cancelled.load(Ordering::Acquire));
    assert!(admission.lock().unwrap().is_empty());
    // All queue reservations must be returned, including failed and cancelled jobs.
    assert!(manager.reserve(256).is_ok());
    manager.finish("run");
    manager.shutdown().await;
    pool.close().await;
    let events = events.lock().unwrap().clone();
    (results, events)
}

fn position(events: &[(String, String)], status: &str, id: &str) -> usize {
    events
        .iter()
        .position(|(event, job)| event == status && job == id)
        .unwrap()
}

#[tokio::test]
async fn failed_extractor_does_not_fail_analyzers_or_later_builtins() {
    // Deliberately select in reverse execution order.
    let (jobs, events) = run(
        &[
            ("image-metadata", Outcome::Complete),
            ("android-firearm", Outcome::Complete),
            ("archive-extractor", Outcome::Failed),
        ],
        None,
    )
    .await;
    assert_eq!(
        jobs.iter().map(|j| j.status.as_str()).collect::<Vec<_>>(),
        ["complete", "complete", "failed"]
    );
    assert_eq!(jobs[2].error.as_deref(), Some("Plugin parser failed"));
    assert!(
        position(&events, "failed", "archive-extractor")
            < position(&events, "started", "android-firearm")
    );
    assert!(
        position(&events, "complete", "android-firearm")
            < position(&events, "started", "image-metadata")
    );
}

#[tokio::test]
async fn failed_analyzer_does_not_fail_its_sibling_or_post_processing() {
    let (jobs, events) = run(
        &[
            ("android-firearm", Outcome::Failed),
            ("another-analyzer", Outcome::Complete),
            ("image-metadata", Outcome::Complete),
        ],
        None,
    )
    .await;
    assert_eq!(
        jobs.iter().map(|j| j.status.as_str()).collect::<Vec<_>>(),
        ["failed", "complete", "complete"]
    );
    let post_processing = position(&events, "started", "image-metadata");
    assert!(position(&events, "failed", "android-firearm") < post_processing);
    assert!(position(&events, "complete", "another-analyzer") < post_processing);
}

#[tokio::test]
async fn worker_errors_and_panics_fail_only_their_own_jobs() {
    let (jobs, events) = run(
        &[
            ("archive-extractor", Outcome::Error),
            ("panicking-analyzer", Outcome::Panic),
            ("another-analyzer", Outcome::Complete),
            ("image-metadata", Outcome::Complete),
        ],
        None,
    )
    .await;
    assert_eq!(
        jobs.iter().map(|j| j.status.as_str()).collect::<Vec<_>>(),
        ["failed", "failed", "complete", "complete"]
    );
    assert_eq!(
        jobs[0].error.as_deref(),
        Some("Plugin worker returned an error")
    );
    assert!(jobs[1]
        .error
        .as_deref()
        .unwrap()
        .contains("Plugin job task failed"));
    let post_processing = position(&events, "started", "image-metadata");
    assert!(position(&events, "failed", "panicking-analyzer") < post_processing);
    assert!(position(&events, "complete", "another-analyzer") < post_processing);
}

#[tokio::test]
async fn failed_builtin_does_not_stop_the_next_builtin() {
    let (jobs, events) = run(
        &[
            ("image-metadata", Outcome::Failed),
            ("map-files", Outcome::Complete),
        ],
        None,
    )
    .await;
    assert_eq!(
        jobs.iter().map(|j| j.status.as_str()).collect::<Vec<_>>(),
        ["failed", "complete"]
    );
    assert!(
        position(&events, "failed", "image-metadata") < position(&events, "started", "map-files")
    );
}

#[tokio::test]
async fn cancelling_one_selected_plugin_does_not_cancel_the_rest() {
    let (jobs, events) = run(
        &[
            ("archive-extractor", Outcome::Complete),
            ("android-firearm", Outcome::Complete),
            ("image-metadata", Outcome::Complete),
        ],
        Some("archive-extractor"),
    )
    .await;
    assert_eq!(
        jobs.iter().map(|j| j.status.as_str()).collect::<Vec<_>>(),
        ["cancelled", "complete", "complete"]
    );
    assert!(!events
        .iter()
        .any(|(event, id)| event == "started" && id == "archive-extractor"));
}
