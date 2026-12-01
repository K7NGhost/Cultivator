# HTML case reports

Open a case, select **Reports**, then **Generate report**. The modal lets you choose a title, examiner, notes and report sections, plus the artifact tags and media classifications to export. Reports always cover every datasource in the case. Select at least one section; the tagged artifact and classified media sections each need at least one tag or classification chosen. The optional browser opening is enabled by default.

Available sections:

- Case information: case identity, reference, description and examiner.
- Tagged artifact records: only rows tagged on the Artifacts page with one of the tags chosen in the modal, from the latest completed run for each datasource/parser. Tags whose row was replaced by a later run (fingerprint no longer matches) are not reported. Artifacts appear in named tables with entry counts, datasource/parser/source details, individual labelled columns and a Tags column listing every tag on the row, inspired by iLEAPP's reports. Parser column labels and timestamp types are retained; undeclared fields of the tagged rows are included too. Nested objects and lists are shown as readable text instead of JSON blocks.
- Classified media: only files whose Media-page classification (Project VIC categories or custom classifications) is chosen in the modal. Non-pertinent categories start unselected. Each classification gets its own table. Every file is copied into the report's `media/` folder; the table links to the copy, shows an inline thumbnail for browser-viewable image formats, and records the SHA-256 of the exported copy alongside any stored hashes. Media classified in File View (not in the gallery) is attributed to the datasource whose imported paths contain it, or listed as not linked to a datasource. Files whose source is no longer readable are listed as not exported.

Evidence sources, timeline events and processing history were removed as report sections; older saved reports that include them still open and list normally.

Reports are saved beside the case database in `reports/<report-id>/report.html`, with exported media in `reports/<report-id>/media/`. Keep the folder together when moving or sharing a report. The HTML includes its styles, a contents list and browser print styling; no external assets or network connection are required. Source values are escaped as text. Known generated/processing timestamps use UTC; original artifact values and timezone information are retained as recorded.

The companion `report.json` records the selection (including chosen tags and classifications), the number of media files exported, generation time, exported row counts, size and SHA-256 of the HTML at generation. The Reports page lists these saved snapshots and offers **Open report** and **Show folder**. Generating another report creates a separate snapshot. Moving the whole case preserves report history because report paths are resolved relative to the current case database.

Generation streams a consistent SQLite snapshot into a private temporary directory and publishes it only after the HTML and manifest are complete. Failed generation removes the incomplete output. Stored source hashes are reported as recorded; the only hashes report generation calculates are those of the exported media copies.

Generate a new report to use the current presentation; existing saved HTML snapshots keep their original contents.

Validation: `cargo test --offline --manifest-path src-tauri/Cargo.toml --lib reports::` covers all-datasource scope, retired-section rejection, latest-run selection, tag and classification filtering, stale tags, media export and links, exports beyond UI pagination, labelled artifact tables, nested values, timestamps, HTML escaping, section selection, empty cases, persisted history, output digest and failed-generation cleanup.
