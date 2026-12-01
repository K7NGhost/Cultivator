//! Image matches are candidates with verified gallery provenance, not captions.
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

async fn item(pool: &SqlitePool, source: &Value) -> Result<Option<Value>, String> {
    let row = sqlx::query("SELECT g.id,g.payload FROM media_gallery_items g JOIN plugin_jobs j ON j.id=g.job_id WHERE g.datasource_id=? AND g.job_id=? AND g.path=? AND g.media_type='image' AND j.status='complete' LIMIT 1")
        .bind(source["datasourceId"].as_str()).bind(source["jobId"].as_str()).bind(source["imagePath"].as_str())
        .fetch_optional(pool).await.map_err(|e|e.to_string())?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut media: Value =
        serde_json::from_str(row.get::<&str, _>("payload")).map_err(|e| e.to_string())?;
    if media["size"] != source["imageSize"]
        || media["modifiedMs"] != source["imageModified"]
        || media["mediaPath"] != source["imageMediaPath"]
    {
        return Ok(None);
    }
    let classified: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name='media_classifications'")
            .fetch_one(pool)
            .await
            .map_err(|e| e.to_string())?;
    if classified != 0 {
        let category: Option<i64> =
            sqlx::query_scalar("SELECT category FROM media_classifications WHERE path=?")
                .bind(source["imagePath"].as_str())
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;
        media["vicCategory"] = json!(category);
    }
    media["galleryRecordId"] = json!(row.get::<String, _>("id"));
    Ok(Some(media))
}

pub(super) async fn verify(pool: &SqlitePool, source: &mut Value) -> Result<bool, String> {
    let Some(media) = item(pool, source).await? else {
        return Ok(false);
    };
    let metadata = media["metadata"].as_array();
    let field = |label: &str| {
        metadata
            .and_then(|fields| fields.iter().find(|field| field["label"] == label))
            .and_then(|field| field["value"].as_str())
    };
    let path = media["path"].as_str().unwrap_or_default();
    let original = match (field("Archive path"), field("Archive member")) {
        (Some(archive), Some(member)) => format!("{archive}!/{member}"),
        _ => path.to_owned(),
    };
    source["source"] = json!(original);
    source["label"] = json!(format!(
        "Image: {}",
        media["name"].as_str().unwrap_or("image")
    ));
    source["recordId"] = json!(format!(
        "image:{}",
        media["galleryRecordId"].as_str().unwrap_or_default()
    ));
    source["verified"] = json!(true);
    source["body"] = json!(format!(
        "Image retrieval candidate\n{}",
        json!({
            "name":media["name"],"sourcePath":original,"width":media["width"],"height":media["height"],
            "matchingBasis":"CLIP text-to-image similarity; a candidate for human review, not a visual caption or confirmed finding",
            "automaticClipLabels":media["clipClassifications"],"cosineSimilarity":1.0-source["distance"].as_f64().unwrap_or(1.0),
            "embeddingModel":source["modelId"]
        })
    ));
    if let Some(methods) = source["methods"].as_array_mut() {
        methods.push(json!("SQLite media provenance"));
    }
    Ok(true)
}

#[tauri::command]
pub async fn case_chat_image_source(database: String, source: Value) -> Result<Value, String> {
    super::ensure_case(&database)?;
    let pool = crate::plugins::open_case_database(&database).await?;
    let result = item(&pool, &source).await;
    pool.close().await;
    result?.ok_or_else(|| {
        "This image citation is no longer current. Search again after the media gallery rescan."
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn verifies_exact_media_version_and_refreshes_manual_classification() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE plugin_jobs(id TEXT,status TEXT); CREATE TABLE media_gallery_items(id TEXT,datasource_id TEXT,job_id TEXT,path TEXT,media_type TEXT,payload TEXT); CREATE TABLE media_classifications(path TEXT,category INTEGER); INSERT INTO plugin_jobs VALUES ('done','complete'),('pending','running'); INSERT INTO media_classifications VALUES('/image.jpg',1);").execute(&pool).await.unwrap();
        let media = json!({"path":"/image.jpg","mediaPath":"/stage/image.jpg","name":"image.jpg","size":100,"modifiedMs":123,"metadata":[{"label":"Archive path","value":"/evidence.zip"},{"label":"Archive member","value":"DCIM/image.jpg"}],"clipClassifications":[]});
        sqlx::query("INSERT INTO media_gallery_items VALUES('media-id','source','done','/image.jpg','image',?)").bind(media.to_string()).execute(&pool).await.unwrap();
        let mut source = json!({"kind":"image","datasourceId":"source","jobId":"done","imagePath":"/image.jpg","imageMediaPath":"/stage/image.jpg","imageSize":100,"imageModified":123,"distance":0.3,"methods":["CLIP"]});
        assert!(verify(&pool, &mut source).await.unwrap());
        assert_eq!(source["source"], "/evidence.zip!/DCIM/image.jpg");
        assert_eq!(
            item(&pool, &source).await.unwrap().unwrap()["vicCategory"],
            1
        );
        assert!(source["body"]
            .as_str()
            .unwrap()
            .contains("not a visual caption"));
        source["jobId"] = json!("pending");
        assert!(!verify(&pool, &mut source).await.unwrap());
        source["jobId"] = json!("done");
        source["imageSize"] = json!(999);
        assert!(!verify(&pool, &mut source).await.unwrap());
        source["imageSize"] = json!(100);
        source["datasourceId"] = json!("other");
        assert!(!verify(&pool, &mut source).await.unwrap());
    }
}
