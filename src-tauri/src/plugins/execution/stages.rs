use super::*;
use crate::jobs::RunControl;
use std::future::Future;

#[cfg(test)]
mod tests;

pub(super) struct Context<'a> {
    pub manager: &'a JobManager,
    pub pool: &'a SqlitePool,
    pub control: &'a RunControl,
    pub priority: i32,
    pub admission: &'a Mutex<HashMap<String, tokio::sync::OwnedSemaphorePermit>>,
}

pub(super) async fn execute<F, Fut, E>(
    context: Context<'_>,
    jobs: Vec<PluginJobRecord>,
    run_job: F,
    emit: E,
) -> Result<(), String>
where
    F: Fn(PluginJobRecord) -> Fut,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
    E: Fn(&PluginJobRecord),
{
    let mut early = Vec::new();
    let mut python = Vec::new();
    let mut late = Vec::new();
    for job in jobs {
        match builtin::plugin(&job.plugin_id) {
            Some(plugin) if plugin.execution_order() < 100 => early.push(job),
            Some(_) => late.push(job),
            None => python.push(job),
        }
    }
    let order = |job: &PluginJobRecord| {
        builtin::plugin(&job.plugin_id).map_or(100, |plugin| plugin.execution_order())
    };
    early.sort_by_key(order);
    late.sort_by_key(order);
    // Keep filesystem producers first and wait for every analyzer before post-processing.
    // Ordering provides access to earlier output; it does not make every job a dependency.
    let stages = early
        .into_iter()
        .map(|job| vec![job])
        .chain(std::iter::once(python))
        .chain(late.into_iter().map(|job| vec![job]));
    for jobs in stages {
        let mut handles = Vec::new();
        let mut failure = None;
        for job in jobs {
            let admission = context
                .admission
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&job.id);
            let Some(job_control) = context.manager.job_control(&job.id) else {
                failure = Some("Plugin job control unavailable".to_string());
                continue;
            };
            if context.control.cancelled.load(Ordering::Acquire)
                || job_control.cancelled.load(Ordering::Acquire)
            {
                if let Err(error) = set_status(
                    context.pool,
                    &job.id,
                    "cancelled",
                    Some("Plugin run cancelled."),
                )
                .await
                {
                    failure = Some(error);
                }
                match load_plugin_job(context.pool, &job.id).await {
                    Ok(job) => emit(&job),
                    Err(error) => failure = Some(error),
                }
                continue;
            }
            let workload = if builtin::plugin(&job.plugin_id)
                .and_then(|p| p.output_directory_name())
                .is_some()
            {
                Workload::Disk
            } else {
                Workload::Cpu
            };
            let id = job.id.clone();
            let work = run_job(job);
            let receiver = context.manager.enqueue_job(
                context.priority,
                workload,
                context.control,
                &job_control,
                async move {
                    // Queue capacity is released on success, failure, cancellation, or unwind.
                    let _admission = admission;
                    work.await
                },
            );
            handles.push((id, receiver));
        }
        // Drain all workers, including after a panic. Only shared infrastructure errors
        // escape the stage; a plugin failure belongs to that job alone.
        for (id, handle) in handles {
            if let Err(error) = handle.await.unwrap_or_else(|e| Err(e.to_string())) {
                if let Err(error) = set_status(context.pool, &id, "failed", Some(&error)).await {
                    failure = Some(error);
                }
            }
            match load_plugin_job(context.pool, &id).await {
                Ok(job) => emit(&job),
                Err(error) => failure = Some(error),
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
    }
    Ok(())
}
