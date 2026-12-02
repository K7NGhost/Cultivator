use super::{html::HtmlReport, types::ReportSection};
use futures_util::TryStreamExt;
use sqlx::{Row, SqliteConnection};
use std::io::Write;
pub async fn count(conn: &mut SqliteConnection) -> Result<u64, String> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='discovery_candidates')",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(|e| e.to_string())?;
    if !exists {
        return Ok(0);
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM discovery_candidates WHERE active=1")
        .fetch_one(conn)
        .await
        .map_err(|e| e.to_string())?;
    Ok(count.max(0) as u64)
}
fn list(value: &str) -> String {
    serde_json::from_str::<Vec<String>>(value)
        .unwrap_or_default()
        .join("; ")
}
pub async fn write<W: Write>(
    conn: &mut SqliteConnection,
    output: &mut HtmlReport<W>,
) -> Result<u64, String> {
    output.start_section(ReportSection::Discovery)?;
    output.note("Observed source structures, deterministic priorities, hypotheses and examiner decisions are different kinds of information. Candidate acceptance indicates relevance only. A validated identity extraction confirms raw source values; it does not validate application-specific semantics. Unknown coverage is not proof of unsupported evidence. Only current saved discovery candidates are included; no overall recoverable-evidence percentage is claimed.")?;
    let count = count(conn).await?;
    output.table(&[
        "Source file",
        "Structure",
        "Coverage",
        "Priority reasons",
        "Candidate review",
    ])?;
    if count > 0 {
        let columns = sqlx::query("PRAGMA table_info(discovery_candidates)")
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| e.to_string())?;
        let observations = if columns
            .iter()
            .any(|r| r.get::<String, _>("name") == "observations")
        {
            "c.observations"
        } else {
            "'[]' AS observations"
        };
        let query=format!("SELECT c.table_name,c.coverage,c.status,{observations},f.path FROM discovery_candidates c JOIN discovery_files f ON c.file_id=f.id WHERE c.active=1 ORDER BY f.path,c.table_name");
        let mut rows = sqlx::query(&query).fetch(&mut *conn);
        while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
            output.row(&[
                row.get("path"),
                row.get("table_name"),
                row.get("coverage"),
                list(row.get("observations")),
                format!("{} (relevance only)", row.get::<String, _>("status")),
            ])?;
        }
    }
    output.end_table(count, 5)?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='discovery_hypotheses')",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(|e| e.to_string())?;
    if exists {
        output.table(&[
            "Source / structure",
            "Unverified interpretation",
            "Supporting observations",
            "Contradictions",
            "Alternative explanations",
            "Validation requirements",
            "Status",
        ])?;
        let mut n = 0;
        let mut rows=sqlx::query("SELECT h.*,f.path,c.table_name FROM discovery_hypotheses h JOIN discovery_candidates c ON c.id=h.candidate_id JOIN discovery_files f ON f.id=c.file_id ORDER BY h.created_at").fetch(&mut *conn);
        while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
            output.row(&[
                format!(
                    "{} / {}",
                    row.get::<String, _>("path"),
                    row.get::<String, _>("table_name")
                ),
                row.get("interpretation"),
                list(row.get("support")),
                list(row.get("contradictions")),
                list(row.get("alternatives")),
                list(row.get("requirements")),
                row.get("status"),
            ])?;
            n += 1;
        }
        drop(rows);
        output.end_table(n, 7)?;
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='discovery_specifications')",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(|e| e.to_string())?;
    if exists {
        output.table(&[
            "Source / structure",
            "Source family hash",
            "Extraction state",
            "Measured validation",
            "Limitations",
        ])?;
        let mut n = 0;
        let mut rows=sqlx::query("SELECT s.*,f.path,c.table_name FROM discovery_specifications s JOIN discovery_candidates c ON c.id=s.candidate_id JOIN discovery_files f ON f.id=c.file_id ORDER BY s.created_at").fetch(&mut *conn);
        while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
            let spec: serde_json::Value =
                serde_json::from_str(row.get("spec_json")).map_err(|e| e.to_string())?;
            let validation: serde_json::Value = row
                .get::<Option<String>, _>("validation_json")
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            output.row(&[format!("{} / {}",row.get::<String,_>("path"),row.get::<String,_>("table_name")),spec["sourceHash"].as_str().unwrap_or("Unavailable").into(),row.get("status"),validation["recordCount"].as_u64().map(|n|format!("{n} raw records, identity transformation")).unwrap_or_else(||"Not validated".into()),"Application-specific field meaning remains unverified; no generated code was executed. Hash: SHA-256 of u64 big-endian DB length + DB bytes, then optional u64 big-endian WAL length + WAL bytes".into()])?;
            n += 1;
        }
        drop(rows);
        output.end_table(n, 5)?;
    }
    output.finish_section(count)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Connection;
    #[tokio::test]
    async fn escaped_discovery_reports_preserve_uncertainty_and_legacy_schema() {
        let mut db = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE discovery_candidates(id TEXT,file_id TEXT,table_name TEXT,coverage TEXT,status TEXT,active INTEGER);CREATE TABLE discovery_files(id TEXT,path TEXT);INSERT INTO discovery_files VALUES('f','/source.db');INSERT INTO discovery_candidates VALUES('c','f','<script>alert(1)</script>','Coverage unknown','Accepted',1);").execute(&mut db).await.unwrap();
        let request:crate::reports::types::ReportRequest=serde_json::from_value(serde_json::json!({"title":"Discovery","examiner":"Examiner","notes":"","sections":["discovery"]})).unwrap();
        let case = crate::reports::types::ReportCase {
            id: "case".into(),
            name: "Case".into(),
            examiner: "Examiner".into(),
            reference: String::new(),
            description: String::new(),
            created_at: "2026".into(),
        };
        let mut output = HtmlReport::new(Vec::new(), &request, &case, "2026", "id").unwrap();
        assert_eq!(write(&mut db, &mut output).await.unwrap(), 1);
        let html = String::from_utf8(output.finish().unwrap()).unwrap();
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("relevance only"));
        assert!(html.contains("Unknown coverage is not proof"));
    }
}
