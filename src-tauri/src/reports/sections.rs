use super::{
    data::Context,
    html::{self, HtmlReport},
    types::*,
};
use sqlx::SqliteConnection;
use std::{io::Write, path::Path};

pub async fn write_section<W: Write>(
    conn: &mut SqliteConnection,
    output: &mut HtmlReport<W>,
    context: &Context,
    request: &ReportRequest,
    section: ReportSection,
    report_dir: &Path,
) -> Result<u64, String> {
    match section {
        ReportSection::CaseInformation => {
            output.section(section, &["Field", "Value"])?;
            let case = &context.case;
            let fields = [
                ("Case name", case.name.clone()),
                ("Case ID", case.id.clone()),
                ("Reference / case number", case.reference.clone()),
                ("Case examiner", case.examiner.clone()),
                ("Report examiner", request.examiner.clone()),
                ("Description", case.description.clone()),
                ("Case created", html::timestamp(&case.created_at)),
            ];
            for (key, value) in &fields {
                output.row(&[key.to_string(), value.clone()])?;
            }
            output.end_section(fields.len() as u64, 2)?;
            Ok(fields.len() as u64)
        }
        ReportSection::MapPoints | ReportSection::DronePoints => {
            super::points::write(conn, output, context, request, section, report_dir).await
        }
        ReportSection::Discovery => super::discovery::write(conn,output).await,
        ReportSection::Artifacts => super::artifacts::write(conn, output, context, request).await,
        ReportSection::Media => {
            super::media::write(conn, output, context, request, report_dir).await
        }
        // Retired sections exist only so older saved reports still load; validation rejects them.
        ReportSection::EvidenceSources | ReportSection::Timeline | ReportSection::ProcessingLog => {
            Err("That report section is no longer available.".into())
        }
    }
}
