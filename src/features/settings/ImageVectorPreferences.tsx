import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { useLocation } from "react-router-dom";
import { Button } from "@/components/ui/button";

interface ImageVectorStatus {
  database?: string;
  message: string;
  running?: boolean;
  processed?: number;
  total?: number;
}

export function ImageVectorPreferences({ database }: { database?: string }) {
  const { pathname } = useLocation();
  const [model, setModel] = useState("openclip-vit-b-32");
  const [status, setStatus] = useState<ImageVectorStatus>();
  const [requesting, setRequesting] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (pathname !== "/settings" || !isTauri()) return;
    let disposed = false;
    const poll = async () => {
      try {
        const next = await invoke<ImageVectorStatus>("image_vector_status");
        if (!disposed) setStatus(next);
      } catch (error) { if (!disposed) setError(String(error)); }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 1500);
    return () => { disposed = true; window.clearInterval(timer); };
  }, [pathname, database]);
  const current = status?.database === database ? status : undefined;
  return <div className="grid gap-2 border-t pt-3" aria-label="Image retrieval indexing" aria-busy={current?.running}>
    <h3 className="font-medium">Image retrieval (CLIP + LanceDB)</h3>
    <p className="text-muted-foreground">New CLIP media classifications also save image embeddings for case chat, reusing the same GPU analysis. Index existing images to include older galleries. Unchanged images are skipped. Download the selected CLIP model under Models first.</p>
    <div className="flex flex-wrap items-center gap-2">
      <select aria-label="Image embedding model" className="h-8 rounded-sm border bg-background px-2" value={model} disabled={requesting || current?.running} onChange={event => setModel(event.target.value)}>
        <option value="openclip-vit-b-32">OpenCLIP ViT-B/32</option>
        <option value="openclip-vit-l-14">OpenCLIP ViT-L/14</option>
      </select>
      <Button size="sm" variant="outline" disabled={!database || !isTauri() || requesting || current?.running} onClick={async () => {
        if (!database) return;
        setRequesting(true); setError("");
        try {
          await invoke("index_case_images", { database, model });
          setStatus({ database, message: "Preparing incremental CLIP image indexing", running: true });
        } catch (error) { setError(String(error)); }
        finally { setRequesting(false); }
      }}>Index existing images</Button>
      {current?.running && <Button size="sm" variant="outline" disabled={requesting} onClick={() => void invoke("cancel_image_index").catch(error => setError(String(error)))}>Stop image indexing</Button>}
    </div>
    <p className="text-muted-foreground" role="status">{current?.message || "Image vectors are stored separately for each case and CLIP model."}</p>
    <progress aria-label="Image indexing progress" className="h-1.5 w-full accent-primary" max={Math.max(1, current?.total ?? 0)} value={current?.running && !current.total ? undefined : current?.processed ?? 0} />
    <p className="text-muted-foreground">Use Images (CLIP) in Chat to retrieve candidate images by description. Citations show the image with shared blur controls. Qwen3-8B uses image metadata and automatic labels; it does not inspect image pixels.</p>
    {error && <p role="alert" className="text-destructive">{error}</p>}
  </div>;
}
