# Local case chat

Open **Chat** from the workspace sidebar. The conversation view includes saved case history, a multiline composer, streaming replies, stop, copy, an evidence-category scope and inspectable source cards. Conversations and source snapshots are stored alongside the case index in `chat.sqlite`, not in browser storage. The history list shows the most recent 100 conversations; opening one loads its most recent 200 messages. Deleting a conversation requires confirmation and does not modify original evidence.

## Setup

Assistant answers render Markdown using `react-markdown` and `remark-gfm`: headings, emphasis, lists, quotes, tables, task lists, and code blocks. Tables and code blocks scroll horizontally when needed. Known evidence tokens such as `[E1]` and `[E1, E2]` remain clickable inside formatted text; unknown references and tokens inside code stay literal. Raw HTML is displayed as text, Markdown images are represented by their alt text, and image evidence remains accessible through verified citation previews. Rendering is memoized so previous answers are not parsed again for every streamed token.

1. Download **Qwen3-8B (Q4_K_M)** in Settings → Models. The official GGUF is approximately 5.03 GB, pinned to revision `7c41481f57cb95916b40956ab2f0b139b296d974` and checked with SHA-256 by the existing model manager. Interrupted downloads can be resumed. Chat never downloads model weights automatically.
2. Index the active case. For semantic retrieval, also download BGE Large and enable Semantic indexing in Settings. Chat can fall back to keyword retrieval with an explicit notice when semantic retrieval is unavailable.
3. Ask a case-specific question. Click a citation or source card to inspect its original record identity, path, retrieval methods and readable excerpt.

First generation provisions a dedicated uv/Python 3.12 environment. Windows x64 systems with an NVIDIA GPU use a checksum-pinned CUDA 12.8 build of the maintained JamePeng llama-cpp-python fork (0.3.40), plus pinned NVIDIA cuBLAS/CUDA runtime packages. No system CUDA toolkit or compiler is required. The wheel selects a compatible CPU instruction backend at runtime, avoiding the unsupported-instruction failure observed with upstream CUDA wheels on Ryzen 5900X. CPU-only Windows systems retain the portable upstream 0.3.19 runtime; other platforms retain their existing CPU provisioning.

CUDA generation requests all model layers, enables GPU KV operations and flash attention, and verifies the backend's actual offloaded-layer report before accepting the worker as ready. Missing, partial or unconfirmed GPU offloading produces an explicit error rather than silently falling back to CPU. The worker keeps Windows DLL-directory handles alive and loads llama/GGML from the same packaged directory so they share one backend registry. Chat reports the detected device when generation starts. The context remains 8192 tokens, with prompt batches of 256, physical batches of 128 and four CPU support threads. Provisioning dependencies needs connectivity; inference runs locally without a model service or evidence uploads. Model weights remain manually downloaded and are reused. The model process is reused between turns and released when the active case changes.

## Retrieval architecture

The composer includes **Thinking mode**, off by default. Enable it for the next question to let the same downloaded Qwen3-8B model reason before answering. Chat shows a Thinking status and streams only the final answer; reasoning text is not displayed or saved in conversation history. Stop works during either phase. The worker reserves up to 2,048 thinking tokens and 1,024 answer tokens within its existing 8,192-token GPU context. Thinking mode therefore uses a smaller evidence/history prompt budget, and may retain fewer excerpts. If the thinking budget is exhausted, it closes that phase and requests the final answer. Fast mode retains its existing prompt budget and sampling settings. Modes can switch between questions without reloading weights. The bounded two-stage generation follows [Qwen's thinking-budget guidance](https://qwen.readthedocs.io/en/latest/getting_started/quickstart.html#thinking-budget).

```mermaid
flowchart TD
  Q[Investigator question] --> R[Rust orchestrator: active case and evidence scope]
  R --> T[Tantivy: planned keyword query]
  R --> B[BGE Large: query embedding]
  B --> L[LanceDB: semantic passages]
  R --> S[SQLite: exact quoted result IDs]
  R --> I[CLIP text tower: question embedding]
  I --> P[LanceDB: image candidates in matching CLIP space]
  T --> F[Reciprocal rank fusion and deduplication]
  L --> F
  S --> F
  P --> F
  F --> V[SQLite provenance checks and bounded exact row lookups]
  V --> C[At most eight evidence excerpts with source IDs]
  C --> M[Local Qwen3-8B]
  M --> A[Streamed draft, citation validation, saved answer and sources]
```

Planning is deterministic query preparation, not arbitrary model-generated SQL. Follow-ups and retries retain recent user topics and application package identifiers extracted from previously verified artifact fields. These are search hints only: each turn retrieves current records and verifies them again. A new explicit topic does not inherit an unrelated application. Focused application queries complement broader keyword search; conversational filler words cannot crowd the application name out of a twelve-term prefix. Semantic queries include the resolved topic and, for code questions, recorded promotional, coupon, verification and other code meanings.

Each search contributes up to 64 candidates. Reciprocal-rank fusion retains a bounded pool until a lightweight query-aware rerank prioritizes exact application identifiers and requested content, such as code-bearing messages, over generic records and deep links. This adds no reranker model download or embedding rebuild. SQLite verifies artifact IDs against the latest completed parser jobs and confirms their source paths. Small source rows are read exactly; large results retain their matching indexed excerpts. Evidence scope means the active case and selected category (all, artifacts, file content or metadata), rather than unrestricted temporal/spatial SQL analysis.

Artifacts retain result IDs, original row indices and paths. LanceDB hits expose their original group identity for exact verification. Stale artifact references are excluded. Answers retain their retrieval warnings and source snapshots so they can be reviewed later even if the index changes.

The generator treats evidence and history as untrusted data. Parsed artifact fields reach the model as structured records with their original result ID and row index instead of double-encoded JSON strings. Partial text remains text. ChatML control tokens and malformed Unicode are escaped, thinking is disabled, context is token-counted, and older history is removed before source excerpts if the budget is exceeded. Code questions inspect recorded message values without assuming software source code; literal codes must be quoted exactly, and missing excerpts cannot establish absence from the case. The worker reports which evidence IDs actually fit the prompt. Rust withholds completed answers with missing or unknown citation IDs, including unknown members of grouped references such as `[E1, E2]`; the UI renders each supplied reference as an inspectable citation. Citation validation proves only that references identify supplied evidence; it does not prove that a claim is entailed. Investigators must verify generated claims against original records.

The model cannot run commands, generate/exercise SQL, open files or browse. Chat history is context, not evidence. No-evidence retrieval returns an explicit limitation without generation; absence from a retrieved sample is not proof of absence from the case. Cancellation during retrieval or generation stops the request; the shared vector worker can resume its checkpointed reconciliation after restarting.

## Image references

CLIP media analysis now saves normalized image features to the case's LanceDB store while classifying. It reuses the existing image forward pass, including images below the classification threshold. ViT-B/32 (512 dimensions) and ViT-L/14 (768 dimensions) use separate tables with pinned weight revisions; neither is mixed with BGE text vectors. Stored provenance includes datasource, media scan job, original image path and image version. An incomplete scan cannot replace published image references. Image vectors live in `<case database>.tantivy-v1/vectors-clip-v1/lance` and load again with the case.

For older galleries, choose **Settings → Search indexing → Image retrieval → Index existing images**, using a manually downloaded CLIP model. This background backfill reads gallery rows in pages of 64, decodes at most eight images per batch, skips unchanged versions, supports cancellation and retries missing/failed images on the next pass. Progress counts images checked, including unchanged and failed images. It uses CUDA when available and rejects silent CPU fallback when an NVIDIA GPU is detected. New model weights are never downloaded by indexing. Runtime dependencies are provisioned on first use. The full image encoder is released after backfill; subsequent searches retain only CLIP text towers to leave GPU memory for BGE and Qwen.

With **All indexed evidence** and semantic retrieval enabled, chat also searches current gallery image vectors. **Images (CLIP)** searches images independently of BGE text indexing. Queries use the matching CLIP text encoder (77-token model context); image requests receive a ranking preference. Each image model contributes up to 32 candidates before fusion. Rust verifies the exact gallery job, datasource, path, size, modification time and media location against SQLite. Rescanned/deleted image references are excluded. Citations show a bounded image preview, original archive member provenance when available and live manual classification. Shared CSAM blur/reveal controls apply to these previews as they do elsewhere in Cultivator.

Qwen3-8B is text-only. It receives image metadata, automatic CLIP candidate labels, similarity and citations, not image pixels. The prompt explicitly distinguishes image matches from confirmed visual observations; investigators must open a cited preview to verify its contents. This provides image retrieval and references, not a vision-language model or image captioning.

Tests exercise both real LanceDB dimensions, persistence, version replacement, job filtering, malformed Unicode, stale SQLite citations and invalid-vector rejection. A smoke test reused classification features for three existing case images with both downloaded backbones on the RTX 4070 SUPER, then reopened each store and retrieved the three images using the matching CUDA text tower. All three images remained retrievable despite falling below the classification threshold; an unreadable image failed independently. A native integration test backfilled a temporary case using those existing image references, reopened its worker, queried the vectors and repeated the incremental pass. Browser checks cover shared blur/reveal, live manual classification, model selection, progress/cancellation and stale-preview rejection. Qwen generated a valid bracketed image citation with 37/37 layers on CUDA while acknowledging the limits of visual interpretation. These checks validate the pipeline, not retrieval quality across every case image.

## Validation boundary

Tests cover rank fusion, citation whitelisting, exact SQLite verification, stale artifact rejection, per-case history persistence, prompt role boundaries, token budgets, GPU offload validation and safe UI rendering. Browser fixtures cover streaming, source inspection, stop, new/history conversations, deletion confirmation and case switching. A real Windows smoke test with the downloaded Qwen3-8B Q4_K_M model on RTX 4070 SUPER confirmed 37/37 layers offloaded to CUDA and streamed a correctly cited synthetic-evidence answer (approximately 65 tokens/second in this short test). This validates GPU generation and the worker protocol; retrieval-answer quality still requires representative case questions, and throughput varies with context size and competing GPU workloads.

Sources: [Official Qwen3-8B GGUF](https://huggingface.co/Qwen/Qwen3-8B-GGUF), [llama-cpp-python](https://llama-cpp-python.readthedocs.io/en/stable/), [pinned CUDA runtime release](https://github.com/JamePeng/llama-cpp-python/releases/tag/v0.3.40-cu128-win-20260608), [dynamic CPU backend support](https://github.com/JamePeng/llama-cpp-python#installation).
