# Discovery validation ? 2026-12-01

## Passed checks

- Production Rust library checking (`cargo check --locked --manifest-path src-tauri/Cargo.toml --lib`); final identifier-bound revision logged in `.cache/discovery-production-final-check.log`.
- TypeScript `npm run typecheck`.
- Discovery/report-specific native tests: 9 passed, 1 explicit microbenchmark ignored by the ordinary test filter. Source identity, signature detection, conservative coverage, durable rejections, malformed SQLite, WAL snapshots and unchanged DB/WAL bytes, raw mixed-type extraction, mandatory validation/approval, duplicate approval rejection, source PK provenance, controlled record changes, and escaped reports with legacy table schemas are covered.
- MCP regressions: 5 passed; case scope epochs, lifecycle, origin protection, disabled semantic access and updated tool definitions preserved.
- ZIP namespace regressions: 5 passed, including flat shared inventory and exact companion membership without bulk extraction.
- Indexing regressions: 9 passed after ZIP inventory integration.
- Report regressions: 10 passed (includes the discovery report test already counted above).
- Job scheduler regressions: 5 passed.
- Existing chat agent scope test passed.
- Python prompt/generation/runtime-helper/planning subset: 20 passed, including a new generic discovery-hypothesis prompt test. No model inference or GPU offload is established by mocks.
- Browser with synthetic IPC and injected case: profiles, source samples, visible unverified hypotheses/alternatives, proposal creation, no approval before validation, required examiner notes, approved-artifact navigation control and file/error explorer passed. Layout inspected at 1440 x 1100. This is not native real-case end-to-end verification.
- `git diff --check`.

## Measured microbenchmark

Command: compiled native test binary, `benchmark_one_million_prefix_profiles --ignored --nocapture`.

1,000,000 repetitions of a known synthetic 66-byte JSON prefix were analyzed in **29,189 ms**, yielding 2,000,000 expected MAC/ISO timestamp pattern observations. Debug test build on this Windows development machine, alongside other checks. This measures only the bounded deterministic prefix analyzer. It is not a million-file inventory benchmark, held-out accuracy evaluation, release-build throughput claim, or peak memory/GPU measurement. Result: `.cache/discovery-microbenchmark.log`.

## Broader suite failures retained explicitly

- `bun test tests`: 206 passed, 1 failed. Unchanged `tests/artifactMessages.test.tsx:155` expects old `justify-end`/`justify-start` classes while the existing component uses DaisyUI `chat-end`/`chat-start`. Discovery did not alter those files. Full frontend suite is not clean.
- Full standalone `test_case_chat.py` run: 20 passed, 2 failures and 2 errors before adding the new passing prompt test. Four existing ChatGpuRuntime cases reach Windows DLL bootstrap despite a mocked llama module and fail because the standalone Anki Python interpreter has no llama.dll. No GPU loader behavior was changed for discovery. The targeted 20-test prompt/planning subset passes. Real Qwen/embedding execution and actual GPU offloading were not retested here.

## Limits / remaining validation

- Source database/WAL working-copy limit 64 MiB, 256 structures, 512 columns per structure, 256 KiB schema output; source samples 20 rows / 16 columns / 2048 chars per cell / 128 KiB total.
- Declarative extraction: 1000 records, 128 columns, 16 KiB cells, 1 MiB raw output. Larger inputs fail; no silently approved partial output.
- Prefix profiles: 64 KiB; numeric and byte reads within first 256 KiB. Entropy is not encryption detection; decoded numbers are not inferred timestamp/coordinate semantics.
- Inspection has a ten-second async timeout; prefix reads/materialization/copy operations are synchronous or blocking tasks and cannot all be interrupted midway. UI pause is between 32-entry scan pages. No hard OS memory ceiling is claimed.
- Schema/profile cache invalidation relies on shared inventory revisions and local WAL metadata. Evidence must be reindexed after changes. Relevance decisions persist by source/table identity and do not validate changed source semantics.
- No secure generated-code execution, cross-platform sandbox assurance, cross-case parser reuse, entire-datasource differential validation, parser repair correctness, competitive comparison, real-device semantic ground truth, precision/recall, release packaging or million-entry end-to-end benchmark is established.
- Case data was not transmitted to any external model or service. Internet research contained generic project/security queries only.

## Direct source exploration regression pass

- Production Rust library check passed (`.cache/discovery-source-production-final.log`), with only the existing unused `artifact_view::catalog` warning.
- TypeScript check passed after adding generic file-observation kinds to the inspector.
- Discovery filter: 10 passed, 1 microbenchmark intentionally ignored. The new integrated test explores a binary file without Discovery preparation, finds a UTF-16LE string at byte 128, seeks to a MAC address at byte 100000, inspects/samples an extensionless-independent SQLite source by path, searches an original package path inside a real ZIP and lazily reads that member, preserves source bytes, rejects non-inventory paths and oversized reads, and preserves a manually proposed binary lead during a later scan.
- Test-only scan serialization was added because two independent fixtures intentionally exercise the production single-scan gate; the default parallel test runner now passes without changing the production gate.
- MCP regressions: 5 passed. The case fixture has a parsed artifact and zero saved discovery files while new source search/read/string tools successfully return real source bytes. Responses explicitly distinguish optional discovery coverage from artifacts. Out-of-inventory paths remain rejected; existing stale-case/disabled-semantic/origin tests pass. Tool listings now expose 22 tools with semantic retrieval enabled (21 without it).
- Native agent scope/truncation tests: 2 passed.
- Python prompt/planning subset: 21 passed; the new test requires generic source-first/binary exploration and prevents treating empty discovery as absent evidence or requiring a browser fallback.
- `git diff --check` passed. No real case data was modified for these tests. Existing broader-suite failure limitations above remain applicable; no real-model inference accuracy claim is added.

Tool read limits remain explicit: source byte windows at most 64 KiB, configurable string minimum 1-64 (default 4), bounded ASCII/UTF-16 encoding candidates, local/image direct seeks, ZIP lazy reads within 16 MiB and optional selected-member materialization beyond that (existing 512 MiB staging limit). Many-string windows may omit strings; use smaller/overlapping windows and verify bytes. This is source exploration, not a promise of full format decoding or parser absence proof.
