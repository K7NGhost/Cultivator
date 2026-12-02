use super::{research, store};
use serde_json::{json, Value};
use sqlx::Row;
/// Numeric decodings are alternate representations of bytes, never an inferred record layout.
#[tauri::command]
pub async fn discovery_decode_bytes(
    case_database_path: String,
    file_id: String,
    offset: u64,
) -> Result<Value, String> {
    if offset > 262144 {
        return Err("Decode within the first 256 KiB".into());
    }
    let pool = crate::plugins::open_case_database(&case_database_path).await?;
    store::ensure(&pool).await?;
    let row = research::file(&pool, &file_id).await?;
    let path: String = row.get("path");
    let source = path.clone();
    let bytes = tokio::task::spawn_blocking(move || {
        crate::evidence::read_prefix(std::path::Path::new(&source), offset as usize + 8)
    })
    .await
    .map_err(|e| e.to_string())??;
    let bytes = bytes.get(offset as usize..).unwrap_or(&[]);
    let mut values = vec![];
    if bytes.len() >= 4 {
        let b: [u8; 4] = bytes[..4].try_into().unwrap();
        for (endian, u, f) in [
            ("little", u32::from_le_bytes(b), f32::from_le_bytes(b)),
            ("big", u32::from_be_bytes(b), f32::from_be_bytes(b)),
        ] {
            values.push(json!({"type":"u32","endian":endian,"value":u}));
            values.push(json!({"type":"f32","endian":endian,"value":f.is_finite().then_some(f)}));
        }
    }
    if bytes.len() >= 8 {
        let b: [u8; 8] = bytes[..8].try_into().unwrap();
        for (endian, i, f) in [
            ("little", i64::from_le_bytes(b), f64::from_le_bytes(b)),
            ("big", i64::from_be_bytes(b), f64::from_be_bytes(b)),
        ] {
            values.push(json!({"type":"i64","endian":endian,"value":i.to_string()}));
            values.push(json!({"type":"f64","endian":endian,"value":f.is_finite().then_some(f)}));
        }
    }
    research::audit(&pool, "Decode bounded numeric bytes", &file_id).await?;
    Ok(
        json!({"sourceFileId":file_id,"sourcePath":path,"offset":offset,"bytesAvailable":bytes.len(),"interpretations":values,"limitations":["These are numeric representations, not verified timestamps, coordinates or record fields. Non-finite floats are shown as unavailable.","No record boundaries or semantic meanings are inferred."]}),
    )
}
