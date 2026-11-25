# Cultivator MCP server

In **Settings → MCP server**, save the port and performance limits, then select
**Start MCP**. Startup is opt-in: select **Start MCP when Cultivator launches**
to restore the server on subsequent launches. **Stop MCP** stops the current
listener without changing that preference. Cultivator must remain running.

The default endpoint is `http://127.0.0.1:38473/mcp`. The server uses the official
[Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk) and
[Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
It accepts supported current and older Streamable HTTP protocol versions using
the SDK's stateless transport. It does not provide the obsolete two-endpoint
HTTP/SSE transport or a stdio executable.

Use **Copy client configuration** for clients that accept a `mcpServers` object
with `url` and `headers`. For clients with a different configuration format,
enter the endpoint and the `Authorization: Bearer <token>` header manually:

```json
{
  "mcpServers": {
    "cultivator": {
      "url": "http://127.0.0.1:38473/mcp",
      "headers": {
        "Authorization": "Bearer <token copied from Settings>"
      }
    }
  }
}
```

Native local MCP clients can connect directly. A remotely hosted client cannot
reach this loopback endpoint without a separate user-configured bridge.

## Tools

| Tool | Existing Cultivator service |
| --- | --- |
| `case_status` | Current case and filesystem, artifact, content, BGE and image indexing readiness |
| `search_index` | Tantivy keyword search with category, offset and page size |
| `search_semantic` | BGE/LanceDB search using existing vectors and downloaded models |
| `retrieve_evidence` | Chat's hybrid retrieval, ranking, SQLite provenance checks and optional CLIP image retrieval, without Qwen generation |
| `list_artifacts` | Cached metadata from the latest completed artifact parser jobs, with search and pagination |
| `read_artifact` | Original artifact payload in bounded JSON text chunks |

Call `case_status` first. Pass its `caseId` to every case tool. For example:

```json
{"caseId":"<current caseId>","query":"phones connected to this vehicle","semantic":true}
```

Use those arguments with `retrieve_evidence`. Its `sources` include original
paths, record/chunk references and artifact IDs/row indices when available.
References such as `E1` identify items in that response only. Cite original
source information alongside those references. Image matches return verified
gallery references and metadata, not image bytes or generated captions.

Search categories are `0` filesystem metadata, `1` artifacts and `2` file
contents; omit the category to search all three. Retrieval additionally supports
`3` for images. Semantic retrieval defaults off for an individual hybrid request;
set `semantic: true` to include BGE and CLIP where available. Disabling semantic
access in MCP settings removes `search_semantic` and rejects semantic/image
retrieval requests.

Search pages are limited to 100 hits and offsets of 10,000. Artifact listings
are limited to 100 entries per page and offsets of 100,000. `read_artifact`
returns `artifactId`, `text`, `total`, `offset`, and `nextOffset`; continue at
`nextOffset` while it is less than `total`. Each text chunk contains at most
32,768 Unicode characters and can split JSON. Tool data is limited to 2 MiB per
response; narrow searches or reduce page sizes when necessary.

Case changes invalidate in-flight results and previous case IDs, including when
the same case is reopened. Indexing setting changes also refresh the scope ID.
Call `case_status` again and retry. Missing indexes/models produce errors or
partial results with warnings; requests never download models or start indexing.

## Access and performance

The listener binds only IPv4 loopback. Every request requires a randomly
generated bearer token; Host and Origin validation is handled by the SDK with
an explicit local allowlist. Request bodies are limited to 64 KiB. There are no
tools for modifying evidence, running SQL, tagging records, importing evidence,
or controlling parser jobs. Artifact metadata retrieval may update Cultivator's
derived catalog cache, just as opening the Artifacts page does.

Settings and the token are saved in `mcp-settings.json` in Cultivator's application
data directory. The token is hidden in Settings until revealed; copying a client
configuration includes it. **Regenerate token** saves a new token and restarts
a running listener, cancelling current requests. Update connected clients after
rotation. Tokens grant access to whichever case is currently open; clients must
still supply its current scope ID.

The default limit is two concurrent evidence queries, with a 120-second timeout.
Configure one to four queries and a 10–300 second timeout. Accepted queries notify
the existing adaptive indexer of activity. Busy requests fail promptly instead
of accumulating a work queue. Stops, restarts, request cancellation, timeouts and
case changes cancel the wrapper's work and signal existing semantic workers to
stop. Existing Tantivy searches already running in blocking workers can finish,
but stale results are discarded.

Saving settings restarts a running server. Saving while stopped does not start
it. Port conflicts are reported in Settings; change the port and save before
starting again.

## Validation

```powershell
bun run typecheck
bun test tests/mcpSettings.test.ts
cargo test --manifest-path src-tauri/Cargo.toml --lib mcp::
cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests
```
