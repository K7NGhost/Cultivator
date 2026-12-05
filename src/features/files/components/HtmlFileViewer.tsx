import { invoke } from "@tauri-apps/api/core";
import { Globe, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { buildHtmlPreviewDocument, decodeHtmlPreview } from "../services/htmlPreview";

export function HtmlFileViewer({ path }: { path: string }) {
  const [attempt, setAttempt] = useState(0);
  const [preview, setPreview] = useState<{ document: string; encoding: string; truncated: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    setPreview(null); setError(null);
    const timer = window.setTimeout(() => {
      if (current) { current = false; setError("HTML preview loading timed out. Retry to load the document."); }
    }, 30_000);
    void invoke<ArrayBuffer>("read_html_preview", { path }).then(buffer => {
      if (!current) return;
      const decoded = decodeHtmlPreview(buffer);
      setPreview({ document: buildHtmlPreviewDocument(decoded.content), encoding: decoded.encoding, truncated: decoded.truncated });
    }).catch((error: unknown) => {
      if (current) setError(error instanceof Error ? error.message : String(error));
    }).finally(() => window.clearTimeout(timer));
    return () => { current = false; window.clearTimeout(timer); };
  }, [path, attempt]);

  return <div className="flex h-full min-h-0 flex-col text-xs">
    <div className="flex h-8 shrink-0 items-center gap-2 border-b px-2">
      <Globe className="size-3.5 text-muted-foreground" aria-hidden="true" /><span>HTML preview</span>
      {preview && <span className="text-[11px] text-muted-foreground">{preview.encoding.toUpperCase()}</span>}
      <Button variant="ghost" size="xs" className="ml-auto" title="Reload HTML preview" onClick={() => setAttempt(value => value + 1)}><RefreshCw className="size-3" />Reload</Button>
    </div>
    {preview?.truncated && <p role="status" className="shrink-0 border-b px-2 py-1 text-[11px] text-muted-foreground">Showing the first 2 MiB. Use Text or Hex to inspect the full file.</p>}
    {error ? <div role="alert" className="flex flex-1 flex-col items-center justify-center gap-2 p-4 text-muted-foreground"><p>{error}</p><Button variant="outline" size="xs" onClick={() => setAttempt(value => value + 1)}>Retry</Button></div>
      : preview ? <iframe key={`${path}:${attempt}`} title="HTML document preview" srcDoc={preview.document} sandbox="" referrerPolicy="no-referrer" className="min-h-0 w-full flex-1 border-0 bg-white" />
      : <div role="status" className="p-2 text-muted-foreground">Loading HTML preview...</div>}
  </div>;
}
