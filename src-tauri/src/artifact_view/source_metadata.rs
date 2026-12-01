//! Read source provenance without transferring artifact table rows to the UI.
use serde_json::{json, Value};
use sqlx::Row;

#[tauri::command]
pub async fn artifact_source_metadata(
    case_database_path: String,
    artifact_id: String,
) -> Result<Value, String> {
    if artifact_id.is_empty() || artifact_id.len() > 256 {
        return Err("Invalid artifact identity".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    let query=format!("SELECT r.file_path,CASE WHEN json_valid(r.payload) THEN json_object('source',json_extract(r.payload,'$.source'),'sources',json_extract(r.payload,'$.sources'),'provenance',json_extract(r.payload,'$.provenance')) ELSE '{{}}' END metadata {} AND r.id=?",super::VISIBLE);
    let row = sqlx::query(&query)
        .bind(&artifact_id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Artifact source is no longer available in the completed parser results")?;
    let metadata: String = row.get("metadata");
    if metadata.len() > 1024 * 1024 {
        return Err("Artifact source metadata exceeds the navigation budget".into());
    }
    let mut value: Value = serde_json::from_str(&metadata).map_err(|e| e.to_string())?;
    value["filePath"] = json!(row.get::<String, _>("file_path"));
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn reads_parent_provenance_without_returning_rows_and_excludes_obsolete_jobs() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("case.sqlite");
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE plugin_jobs(id TEXT,datasource_id TEXT,plugin_id TEXT,status TEXT,started_at TEXT); CREATE TABLE plugin_results(id TEXT,job_id TEXT,file_path TEXT,result_kind TEXT,payload TEXT); INSERT INTO plugin_jobs VALUES('latest','phone','parser','complete','2026');").execute(&pool).await.unwrap();
        let payload = json!({"table":{"rows":[{"name":"example"}]},"sources":[{"filePath":"/case/phone.zip","provenance":{"archiveMember":"phone/contacts.db"}}]});
        sqlx::query("INSERT INTO plugin_results VALUES('record','latest','/case/phone.zip','custom_table',?)").bind(payload.to_string()).execute(&pool).await.unwrap();
        let result = artifact_source_metadata(path.to_string_lossy().into_owned(), "record".into())
            .await
            .unwrap();
        assert_eq!(
            result["sources"][0]["provenance"]["archiveMember"],
            "phone/contacts.db"
        );
        assert!(result.get("table").is_none());
        assert!(
            artifact_source_metadata(path.to_string_lossy().into_owned(), "missing".into())
                .await
                .is_err()
        );
        sqlx::query("UPDATE plugin_jobs SET status='running' WHERE id='latest'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            artifact_source_metadata(path.to_string_lossy().into_owned(), "record".into())
                .await
                .is_err()
        );
        pool.close().await;
    }
}
