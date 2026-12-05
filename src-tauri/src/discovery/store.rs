use sqlx::{Row, SqlitePool};
pub async fn ensure(pool: &SqlitePool) -> Result<(), String> {
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS discovery_state(id INTEGER PRIMARY KEY CHECK(id=1),cursor TEXT NOT NULL,session TEXT NOT NULL,done INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS discovery_files(id TEXT PRIMARY KEY,path TEXT NOT NULL,datasource TEXT NOT NULL,fingerprint TEXT NOT NULL,size INTEGER NOT NULL,format TEXT NOT NULL,coverage TEXT NOT NULL,schema_json TEXT NOT NULL,error TEXT,observed_at TEXT NOT NULL,metadata_json TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS discovery_candidates(id TEXT PRIMARY KEY,file_id TEXT NOT NULL,table_name TEXT NOT NULL,coverage TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'Discovered',active INTEGER NOT NULL DEFAULT 1,updated_at TEXT NOT NULL,UNIQUE(file_id,table_name));
 CREATE INDEX IF NOT EXISTS discovery_candidate_status ON discovery_candidates(status,updated_at);
 CREATE INDEX IF NOT EXISTS discovery_file_datasource ON discovery_files(datasource,format);
 CREATE TABLE IF NOT EXISTS discovery_events(id INTEGER PRIMARY KEY,session TEXT NOT NULL,action TEXT NOT NULL,subject TEXT NOT NULL,created_at TEXT NOT NULL);")
 .execute(pool).await.map_err(|e|e.to_string())?;
    for (table, column, declaration) in [
        ("discovery_files", "present", "INTEGER NOT NULL DEFAULT 1"),
        ("discovery_files", "profile_json", "TEXT"),
        (
            "discovery_candidates",
            "priority",
            "INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "discovery_candidates",
            "observations",
            "TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "discovery_candidates",
            "kind",
            "TEXT NOT NULL DEFAULT 'SQLite table'",
        ),
        (
            "discovery_files",
            "metadata_json",
            "TEXT NOT NULL DEFAULT '{}'",
        ),
    ] {
        let columns = sqlx::query(&format!("PRAGMA table_info({table})"))
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
        if !columns.iter().any(|r| r.get::<String, _>("name") == column) {
            sqlx::query(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
            ))
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    sqlx::raw_sql("CREATE INDEX IF NOT EXISTS discovery_file_present ON discovery_files(present,format);
      CREATE INDEX IF NOT EXISTS discovery_candidate_active ON discovery_candidates(active,priority DESC,id);
      CREATE TABLE IF NOT EXISTS discovery_comparisons(id TEXT PRIMARY KEY,result_json TEXT NOT NULL,created_at TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS discovery_hypotheses(id TEXT PRIMARY KEY,candidate_id TEXT NOT NULL,interpretation TEXT NOT NULL,support TEXT NOT NULL,contradictions TEXT NOT NULL,alternatives TEXT NOT NULL,requirements TEXT NOT NULL,status TEXT NOT NULL,created_at TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS discovery_specifications(id TEXT PRIMARY KEY,candidate_id TEXT NOT NULL,spec_json TEXT NOT NULL,validation_json TEXT,status TEXT NOT NULL,created_at TEXT NOT NULL);")
      .execute(pool).await.map_err(|e|e.to_string())?;
    Ok(())
}
