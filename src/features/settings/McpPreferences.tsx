import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { defaultMcpConfig, getMcpStatus, mcpClientConfiguration, rotateMcpToken, saveMcpSettings, startMcp, stopMcp, type McpConfig, type McpStatus } from "./mcpSettings";

export function McpPreferences() {
  const [status, setStatus] = useState<McpStatus>();
  const [draft, setDraft] = useState<McpConfig>({ ...defaultMcpConfig });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [showToken, setShowToken] = useState(false);
  const [showConfiguration, setShowConfiguration] = useState(false);
  const mounted = useRef(true);
  const loaded = useRef(false);
  const native = isTauri();
  useEffect(() => {
    mounted.current = true;
    if (!native) return () => { mounted.current = false; };
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const next = await getMcpStatus();
        if (!stopped) {
          setStatus(next);
          if (next.initialized && !loaded.current) { setDraft(next.config); loaded.current = true; }
        }
      } catch (error) { if (!stopped) setError(String(error)); }
      if (!stopped) timer = setTimeout(() => void poll(), 2000);
    }
    void poll();
    return () => { stopped = true; mounted.current = false; clearTimeout(timer); };
  }, [native]);
  async function act(operation: () => Promise<McpStatus>, success: string, updateDraft = false) {
    setBusy(true); setError(""); setMessage("");
    try {
      const next = await operation();
      if (mounted.current) { setStatus(next); if (updateDraft) setDraft(next.config); setMessage(success); }
    } catch (error) { if (mounted.current) setError(String(error)); }
    finally { if (mounted.current) setBusy(false); }
  }
  async function copy(value: string, label: string) {
    try { await navigator.clipboard.writeText(value); setMessage(`${label} copied.`); setError(""); }
    catch { setError("Clipboard access is unavailable. Reveal the value and copy it manually."); }
  }
  const ready = native && status?.initialized;
  const changed = !!status && JSON.stringify(draft) !== JSON.stringify(status.config);
  return <section className="grid gap-3 text-xs" aria-label="MCP server">
    <div className="flex items-center justify-between border-b pb-1"><h2 className="font-medium">MCP server</h2><span className={status?.running ? "text-green-600 dark:text-green-400" : "text-muted-foreground"}>{status?.running ? "Running" : "Stopped"}</span></div>
    <p className="text-muted-foreground">Connect an external AI client to the open case using Streamable HTTP. Tools provide keyword and semantic search, verified evidence references, artifact metadata, and original artifact data.</p>
    <p className="text-muted-foreground">Local connections only (127.0.0.1), with a required bearer token. Tools read evidence and reuse existing indexes; they do not run parsers or download models. Cultivator must remain open.</p>
    {!native && <p role="status">MCP controls are available in the Cultivator desktop app.</p>}
    {native && !status && !error && <p role="status">Loading MCP settings…</p>}
    <form className="grid gap-3" onSubmit={event => { event.preventDefault(); void act(() => saveMcpSettings(draft), status?.running ? "MCP settings saved and server restarted." : "MCP settings saved.", true); }}>
      <fieldset disabled={!ready || busy} className="grid gap-3">
        <label className="grid grid-cols-[13rem_minmax(0,1fr)] items-center gap-2">Local port<Input aria-label="MCP port" type="number" className="h-8 text-xs" min={1024} max={65535} step={1} required value={Number.isFinite(draft.port) ? draft.port : ""} onChange={event => setDraft({ ...draft, port: event.target.valueAsNumber })} /></label>
        <label className="flex items-center gap-2"><input type="checkbox" checked={draft.autoStart} onChange={event => setDraft({ ...draft, autoStart: event.target.checked })} />Start MCP when Cultivator launches</label>
        <label className="flex items-center gap-2"><input type="checkbox" checked={draft.allowSemantic} onChange={event => setDraft({ ...draft, allowSemantic: event.target.checked })} />Allow semantic and image retrieval using downloaded models</label>
        <label className="grid grid-cols-[13rem_minmax(0,1fr)] items-center gap-2">Concurrent evidence queries<Input aria-label="MCP concurrent queries" type="number" className="h-8 text-xs" min={1} max={4} step={1} required value={Number.isFinite(draft.maxConcurrentRequests) ? draft.maxConcurrentRequests : ""} onChange={event => setDraft({ ...draft, maxConcurrentRequests: event.target.valueAsNumber })} /></label>
        <label className="grid grid-cols-[13rem_minmax(0,1fr)] items-center gap-2">Query timeout (seconds)<Input aria-label="MCP query timeout" type="number" className="h-8 text-xs" min={10} max={300} step={1} required value={Number.isFinite(draft.timeoutSeconds) ? draft.timeoutSeconds : ""} onChange={event => setDraft({ ...draft, timeoutSeconds: event.target.valueAsNumber })} /></label>
        <p className="text-muted-foreground">Lower concurrency keeps investigations responsive. Saving while running restarts the server and cancels its current requests. Turning off launch-at-startup leaves a manually started server running.</p>
        <div className="flex flex-wrap gap-2"><Button size="sm" type="submit" disabled={!changed}>Save MCP settings</Button>
          <Button size="sm" type="button" variant="outline" disabled={status?.running || changed} onClick={() => void act(startMcp, "MCP server started.")}>Start MCP</Button>
          <Button size="sm" type="button" variant="outline" disabled={!status?.running} onClick={() => void act(stopMcp, "MCP server stopped.")}>Stop MCP</Button></div>
        {changed && <p className="text-muted-foreground">Save changes before starting. Connection details below reflect the saved settings.</p>}
      </fieldset>
    </form>
    <div className="grid gap-2 rounded-sm border p-3">
      <label className="grid gap-1">Endpoint<Input aria-label="MCP endpoint" className="h-8 text-xs" readOnly value={status?.endpoint ?? ""} /></label>
      <p className="break-all text-muted-foreground">Active case: {status?.database ?? "No case open. Open a case to make its evidence available."}</p>
      <label className="grid gap-1">Bearer token<Input aria-label="MCP bearer token" autoComplete="off" className="h-8 font-mono text-xs" readOnly type={showToken ? "text" : "password"} value={status?.token ?? ""} /></label>
      <div className="flex flex-wrap gap-2"><Button size="xs" type="button" variant="outline" disabled={!ready} onClick={() => setShowToken(!showToken)}>{showToken ? "Hide token" : "Reveal token"}</Button>
        <Button size="xs" type="button" variant="outline" disabled={!ready} onClick={() => void copy(status!.token, "Token")}>Copy token</Button>
        <Button size="xs" type="button" variant="outline" disabled={!ready || busy || changed} onClick={() => void act(rotateMcpToken, "Access token replaced. Update connected clients with the new token.")}>Regenerate token</Button></div>
      <p className="text-muted-foreground">Use the endpoint and an Authorization: Bearer header in your MCP client. Regenerating the token disconnects existing requests. Anyone with the token can read the active case through these tools.</p>
      <div className="flex flex-wrap gap-2"><Button size="xs" type="button" variant="outline" disabled={!ready} onClick={() => void copy(mcpClientConfiguration(status!), "Client configuration")}>Copy client configuration</Button>
        <Button size="xs" type="button" variant="ghost" disabled={!ready} onClick={() => setShowConfiguration(!showConfiguration)}>{showConfiguration ? "Hide configuration" : "Show configuration"}</Button></div>
      {showConfiguration && status && <pre aria-label="MCP client configuration" className="max-h-64 overflow-auto whitespace-pre-wrap break-all rounded-sm bg-muted/30 p-2 font-mono text-[11px] select-text">{mcpClientConfiguration(status)}</pre>}
    </div>
    {(error || status?.error) && <p role="alert" className="break-words text-destructive">{error || status?.error}</p>}
    <p role="status" className="min-h-4 text-muted-foreground">{busy ? "Updating MCP server…" : message}</p>
  </section>;
}
