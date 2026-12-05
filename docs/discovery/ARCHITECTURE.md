# Discovery architecture assessment

Inspected 2026-12-01. Milestone 1 is deterministic and case local.

| Existing subsystem | Integration |
|---|---|
| `src-tauri/src/lib.rs` | Tauri command registry; new discovery module follows existing command pattern. |
| `src/features/cases/services/caseDatabase.ts`, `plugins::open_case_database` | Existing case SQLite, WAL, serialized writes; authoritative discovery tables live here. |
| `indexing/engine.rs`, `store.rs`, `persistence.rs` | Three-stage Tantivy index; durable `items(stage,key,fingerprint,source,size,data)` checkpoint ledger. Discovery consumes stage 0 using keyset pages, never creates a second filesystem crawler. |
| `evidence/access.rs`, `zip_browser/` | Indexed disk image manifests, ZIP namespace, bounded readers and lazy extraction. Use evidence prefix reads for signatures. |
| `plugins.rs`, `plugins/artifact_spool.rs`, `plugins/job_persistence.rs` | Plugin jobs/results and latest successful runs; JSON table artifacts. File references are evidence of representation, not exhaustive recovery. |
| `scripting/`, `plugins/builtin/` | Existing Python runtime and mobile plugin adapters retained. A venv is not a generated-code security sandbox. |
| `indexing/vectors.rs`, `indexing/images.rs` | Existing Python embedding workers and case vector integrations; no new vector store required. |
| `chat/agent.rs`, `chat/investigation.rs` | Existing local tool-driven Qwen investigations; future discovery tools can reuse budgets, cancellation and repetition control. |
| `mcp/tools.rs`, `mcp/transport.rs` | Existing case-scoped typed MCP transport retained; discovery endpoints deferred to milestone 3. |
| `jobs/manager.rs` | Plugin-specific bounded resource scheduler; discovery uses one bounded page per command, with persistent cursor and a process-wide gate, rather than pretending to be a plugin. |
| `app/AppShell.tsx`, `AppSidebar.tsx`, UI_DESIGN_RULES.md | Persistent React workspaces, compact shadcn controls and tables. New /discovery route. |
| `reports/`, `artifact_view.rs` | Existing human-readable reporting/catalog; future discovery report sections must preserve hypothesis/observed distinctions. |

Coverage contract: an exact successful artifact `file_path` match means partial file representation only. No match is coverage unknown, never proof that no parser exists. Optional `payload.discoveryProvenance.tables` lists exact table names represented by that result; these imply partial representation, never full coverage. Other granular provenance remains unknown. No plugin output is silently modified.

Initial constraint: the filesystem ledger did not enumerate raw archive members. This pass extends the shared ZIP inventory; TAR/compressed TAR members and nonstandard ZIP filename recognition remain outside that integration. Absent archive members must not be reported analyzed. Imported image manifests and already indexed extracted paths work through the existing evidence layer. Archive expansion stays in the shared indexer, not a parallel discovery traversal.

New tables: discovery_state (cursor/session), discovery_files (stable path identity, metadata fingerprint, retained inventory metadata, detected format, coverage, schema, errors), discovery_candidates (stable source/table identity, review state), discovery_events (session/audit). Case database supplies case identity. Datasource mapping uses existing datasource paths with component boundaries. Profiles invalidate on metadata fingerprint changes. Rejected decisions survive unchanged reprocessing.

## Expanded integration

`zip_browser::inventory` pages the existing indexed namespace without decompression or a second archive database. `indexing::engine` incorporates these virtual paths into its existing stage-0 ledger. Archive provenance is retained in inventory metadata and used for datasource mapping. ZIP SQLite companion lookup uses exact sibling names, never arbitrary member path extraction.

Discovery modules now separate persistence/migrations (`store`), SQLite working snapshots (`sqlite`), deterministic byte profiling/ranking (`profile`), bounded case research tools (`research`), deleted inventory reconciliation (`reconcile`), declarative raw extraction (`specification`), controlled comparisons (`differential`) and numeric byte decoding (`binary`). Tauri commands are registered in the existing registry. No separate model runtime or search database was introduced.

New authoritative case tables: `discovery_hypotheses`, `discovery_specifications`, `discovery_comparisons`; candidates additionally retain active state, deterministic priority, observation reasons and kind. Files retain availability state and cached profile JSON. Migrations are additive. `discovery_events` audits research/decisions; existing chat storage retains Qwen investigation checkpoints/tool history.

MCP tools: list_discovery_candidates, get_evidence_coverage, get_discovery_candidate, list_unparsed_files, profile_file, sample_database_records, read_file_bytes, create_hypothesis. File/byte tools accept inventoried IDs, not filesystem paths. Existing MCP active-case epoch checks, request concurrency, cancellation, timeout and 2 MiB response ceiling remain in force. Hypotheses are explicitly unverified. Parser/extraction approval is never exposed to the model.

The existing Qwen tool loop discovers these definitions directly; discovery research requires All evidence scope. The composer receives a candidate investigation prompt without automatically sending it. Models still require the existing manual download flow. Research sources use original source paths in E references where available.

Reports reuse the existing snapshot, HTML escaping, report storage and manifest flow. Raw approved extracts use existing plugin_jobs/plugin_results with a custom_table payload and per-row file/table/PK/source-family hash provenance. No executable plugin is installed or existing plugin behavior rewritten.

## Source-first MCP exploration

`discovery/explore.rs` reads the existing stage-0 checkpoint ledger directly, without requiring discovery_files or discovery_candidates. Exact indexed source paths authorize reads; arbitrary host paths and parent traversal are rejected. Search returns source metadata and continuation cursors. Local/image reads reuse EvidenceReader seek, and ZIP reads reuse existing selected-member prefix/materialization services. Model-requested candidate proposals register source metadata lazily and persist only unverified observations.

MCP case_status now identifies parsed artifacts, filesystem evidence and optional discovery leads as separate collections. Coverage/candidate responses explicitly state they are not artifact catalogs and supply source-first continuation tools. Native Qwen uses the same tools, confined to All evidence scope, and receives generic source exploration guidance. Byte/source observations are not promoted to semantic evidence automatically.
