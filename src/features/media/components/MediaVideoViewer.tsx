import { useEffect, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { LoaderCircle } from "lucide-react";
import ReactPlayer from "react-player";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import type { MediaItem } from "../model/types";

export default function MediaVideoViewer({ item, onClose }: { item: MediaItem; onClose: () => void }) {
  const [source, setSource] = useState<string>();
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [incomplete, setIncomplete] = useState<{ availableBytes: number; expectedBytes: number } | null>(null);
  const [segments, setSegments] = useState<string[]>([]);
  const [notice, setNotice] = useState<string | null>(null);
  const archivePath = item.metadata?.find(field => field.label === "Archive path")?.value;
  const archiveMember = item.metadata?.find(field => field.label === "Archive member")?.value;
  const [previousFocus] = useState(() => document.activeElement instanceof HTMLElement ? document.activeElement : null);

  useEffect(() => {
    let current = true;
    setSource(undefined);
    setLoaded(false);
    setFailed(false);
    setIncomplete(null);
    setSegments([]);
    setNotice(null);
    invoke<string>("ensure_evidence_file", { path: item.mediaPath || item.path }).then(async path => {
      const preview = await invoke<{ path: string; incomplete: typeof incomplete; segments: string[]; notice: string | null }>("prepare_video_preview", { path, archivePath, archiveMember });
      if (current) {
        setSource(convertFileSrc(preview.path)); setIncomplete(preview.incomplete);
        setSegments(preview.segments); setNotice(preview.notice);
      }
    }).catch(() => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [item.mediaPath, item.path, archivePath, archiveMember, attempt]);

  return (
    <Dialog open onOpenChange={open => { if (!open) onClose(); }}>
      <DialogContent className="flex h-[min(92vh,60vw,60rem)] w-[96vw] max-w-none flex-col gap-0 overflow-hidden p-0 sm:max-w-[96rem]"
        onCloseAutoFocus={event => {
          if (previousFocus?.isConnected) { event.preventDefault(); previousFocus.focus({ preventScroll: true }); }
        }}>
        <header className="shrink-0 border-b px-3 py-2 pr-12">
          <DialogTitle className="truncate text-sm" title={item.name}>{item.name}</DialogTitle>
          <DialogDescription className="mt-1 truncate text-xs" title={item.path}>{item.path}</DialogDescription>
        </header>
        {segments.length > 0 && <details className="shrink-0 border-b bg-muted px-3 py-2 text-xs">
          <summary>Preview assembled from {segments.length} Snapchat cache segments. Original evidence is unchanged.</summary>
          <ul className="mt-1 max-h-24 overflow-auto break-all">{segments.map(segment => <li key={segment}>{segment}</li>)}</ul>
        </details>}
        {incomplete && <div role="note" className="shrink-0 border-b bg-muted px-3 py-2 text-xs">
          <strong>Incomplete video file.</strong> Only {incomplete.availableBytes.toLocaleString()} of at least {incomplete.expectedBytes.toLocaleString()} expected bytes are present.
          {" "}The recorded duration may exceed the available footage, so playback can end early or jump to the end. Missing footage cannot be played from this file.
        </div>}
        {notice && <p role="note" className="shrink-0 border-b px-3 py-2 text-xs">{notice}</p>}
        <div className="relative min-h-0 flex-1 overflow-hidden bg-black">
          {source && !failed && <ReactPlayer key={source} src={source} controls playing playsInline
            width="100%" height="100%" style={{ backgroundColor: "black", objectFit: "contain" }}
            onLoadedData={() => setLoaded(true)} onError={() => setFailed(true)} />}
          {!loaded && !failed && <div role="status" className="pointer-events-none absolute inset-0 flex items-center justify-center gap-2 text-sm text-white">
            <LoaderCircle className="size-5 animate-spin" />Loading video...
          </div>}
          {failed && <div role="alert" className="absolute inset-0 flex flex-col items-center justify-center gap-3 p-4 text-center text-sm text-white">
            <p>This video could not be played. The file may be unavailable or its format unsupported.</p>
            <Button variant="secondary" size="sm" onClick={() => setAttempt(value => value + 1)}>Retry</Button>
          </div>}
        </div>
      </DialogContent>
    </Dialog>
  );
}
