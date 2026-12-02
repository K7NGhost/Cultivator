use sqlx::{Connection, Executor};
use std::path::Path;
/// Reconcile against the authoritative inventory only after finishing a pass.
pub async fn removed(database: &str) -> Result<(), String> {
    let ledger = crate::indexing::engine_root(Path::new(database)).join("checkpoints.sqlite");
    if !ledger.is_file() {
        return Err("Inventory disappeared before reconciliation".into());
    }
    let mut connection = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(database)
            .busy_timeout(std::time::Duration::from_secs(30)),
    )
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query("ATTACH DATABASE ? AS inventory")
        .bind(ledger.to_string_lossy().as_ref())
        .execute(&mut connection)
        .await
        .map_err(|e| e.to_string())?;
    connection
        .execute("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    connection.execute("UPDATE discovery_files SET present=0 WHERE NOT EXISTS(SELECT 1 FROM inventory.items i WHERE i.stage=0 AND i.key=discovery_files.path)").await.map_err(|e|e.to_string())?;
    connection.execute("UPDATE discovery_candidates SET active=0 WHERE file_id IN (SELECT id FROM discovery_files WHERE present=0)").await.map_err(|e|e.to_string())?;
    connection
        .execute("COMMIT")
        .await
        .map_err(|e| e.to_string())?;
    connection.close().await.map_err(|e| e.to_string())?;
    Ok(())
}
