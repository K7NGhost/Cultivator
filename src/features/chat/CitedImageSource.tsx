import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { LoaderCircle } from "lucide-react";
import type { MediaItem } from "@/features/media/model/types";
import { MediaImagePreview } from "@/features/media/components/MediaImagePreview";
import { CsamImageBlurToggle, useCsamImageReveal } from "@/features/media/components/CsamImageBlur";
import { MEDIA_CLASSIFICATION_CHANGED_EVENT } from "@/features/media/services/mediaRepository";
import type { EvidenceSource } from "./chatApi";

export function CitedImageSource({ database, source }: { database: string; source: EvidenceSource }) {
  return <ImageSource key={`${database}:${source.group}:${source.imageSize}:${source.imageModified}`} database={database} source={source} />;
}

function ImageSource({ database, source }: { database: string; source: EvidenceSource }) {
  const [item, setItem] = useState<MediaItem | null>(null);
  const [error, setError] = useState("");
  const csam = useCsamImageReveal(item);
  useEffect(() => {
    let current = true;
    let version = 0;
    setItem(null); setError("");
    const load = () => {
      const request = ++version;
      return invoke<MediaItem>("case_chat_image_source", { database, source })
        .then(item => { if (current && request === version) { setItem(item); setError(""); } })
        .catch(error => { if (current && request === version) { setItem(null); setError(String(error)); } });
    };
    void load();
    const changed = (event: Event) => {
      const detail = (event as CustomEvent<{ caseDatabasePath: string; sourcePath: string; category: number | null }>).detail;
      if (detail.caseDatabasePath !== database || detail.sourcePath !== source.imagePath) return;
      setItem(item => item ? { ...item, vicCategory: detail.category } : item);
      void load();
    };
    window.addEventListener(MEDIA_CLASSIFICATION_CHANGED_EVENT, changed);
    return () => { current = false; window.removeEventListener(MEDIA_CLASSIFICATION_CHANGED_EVENT, changed); };
  }, [database, source]);
  if (error) return <p className="mb-3 text-xs text-destructive" role="alert">{error}</p>;
  if (!item) return <p className="mb-3 flex items-center gap-2 text-muted-foreground"><LoaderCircle className="size-3.5 animate-spin" />Loading cited image…</p>;
  return <div className="mb-3 grid gap-2">
    <div className="relative h-60 overflow-hidden rounded-md border bg-muted/30">
      <MediaImagePreview caseDatabasePath={database} item={item} fit="contain" edge={512} retain showFaceBoxes={false} revealCsam={csam.revealed} className="size-full" />
    </div>
    {csam.classified && <CsamImageBlurToggle revealed={csam.revealed} onToggle={csam.toggle} />}
    <p className="text-[11px] text-muted-foreground">Candidate image match from CLIP similarity. Inspect the image to confirm its contents.</p>
  </div>;
}
