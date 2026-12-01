import { useState, type FormEvent } from "react";
import { Gauge, Images } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { clearPreparedThumbnails, preparedThumbnails } from "../media/services/preparedThumbnails";
import {
  applyPerformanceSettings, defaultPerformanceSettings, getAnalysisMode, nativeMemoryMb,
  performancePresets, recordCacheBytes, saveAnalysisMode, thumbnailCacheBytes,
  thumbnailConcurrency, usePerformanceSettings, type AnalysisMode,
} from "./performanceSettings";
import { SettingsSection } from "./SettingsSection";

export function MediaGalleryPreferences() {
  const applied = usePerformanceSettings();
  const [draft, setDraft] = useState(applied);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState("");
  const changed = draft.memoryMb !== applied.memoryMb || draft.screensAhead !== applied.screensAhead || draft.screensBehind !== applied.screensBehind;

  async function save(event: FormEvent) {
    event.preventDefault();
    setSaving(true); setMessage("");
    try { await applyPerformanceSettings(draft); setMessage("Gallery settings saved."); }
    catch (error) { setMessage(`Could not save settings: ${String(error)}`); }
    finally { setSaving(false); }
  }

  return <SettingsSection title="Media gallery performance" description="Memory budget, thumbnail caching and scroll loading." icon={Images}
    status={saving ? "Saving..." : changed ? "Unsaved changes" : `${applied.memoryMb} MiB budget`}>
    <form onSubmit={event => void save(event)} className="grid gap-3">
      <p className="text-muted-foreground">Choose Memory saver for a low-memory laptop, or increase caching and loading speed on a more powerful system. Automatic defaults use Memory saver when system memory cannot be detected.</p>
      <div className="flex flex-wrap gap-2" aria-label="Performance presets">
        {Object.entries(performancePresets).map(([name, preset]) => (
          <Button key={name} size="sm" variant="outline" type="button" disabled={saving} onClick={() => setDraft({ ...preset })}>{name}</Button>
        ))}
      </div>
      <label className="grid grid-cols-[minmax(0,13rem)_8rem] items-center gap-2">Managed memory budget (MiB)
        <Input aria-label="Managed memory budget (MiB)" className="h-8 rounded-sm text-xs" type="number" min={192} max={8192} step={1} required value={draft.memoryMb} onChange={event => setDraft({ ...draft, memoryMb: event.target.valueAsNumber })} />
      </label>
      <p className="text-muted-foreground">{nativeMemoryMb(draft)} MiB for native thumbnail workers, {Math.floor(thumbnailCacheBytes(draft) / 1048576)} MiB for decoded thumbnails, and {Math.floor(recordCacheBytes(draft) / 1048576)} MiB for gallery records. These are working estimates; browser overhead and other app features add to total RAM use.</p>
      <label className="grid grid-cols-[minmax(0,13rem)_8rem] items-center gap-2">Screens ahead of scrolling
        <Input aria-label="Screens ahead of scrolling" className="h-8 rounded-sm text-xs" type="number" min={0} max={20} required value={draft.screensAhead} onChange={event => setDraft({ ...draft, screensAhead: event.target.valueAsNumber })} />
      </label>
      <label className="grid grid-cols-[minmax(0,13rem)_8rem] items-center gap-2">Screens behind scrolling
        <Input aria-label="Screens behind scrolling" className="h-8 rounded-sm text-xs" type="number" min={0} max={10} required value={draft.screensBehind} onChange={event => setDraft({ ...draft, screensBehind: event.target.valueAsNumber })} />
      </label>
      <p className="text-muted-foreground">The lookahead follows your scroll direction and fits within the memory budget. Cached images can appear immediately; fast scrolling or large jumps can still need loading. Refreshing the gallery revalidates the evidence snapshot.</p>
      <p className="text-muted-foreground">Up to {thumbnailConcurrency(draft)} image previews load at once. Leaving the gallery releases its image cache. Images that exceed safe decoding limits show an unavailable preview.</p>
      <div className="flex flex-wrap gap-2 border-t pt-2">
        <Button size="sm" type="submit" disabled={saving}>{saving ? "Saving..." : "Apply gallery settings"}</Button>
        <Button size="sm" variant="outline" type="button" disabled={saving} onClick={() => setDraft({ ...defaultPerformanceSettings })}>Restore defaults</Button>
        <Button size="sm" variant="outline" type="button" onClick={() => { const count = preparedThumbnails.size; clearPreparedThumbnails(); setMessage(`Cleared ${count} thumbnails from RAM. Disk thumbnails remain available.`); }}>Clear thumbnail RAM cache</Button>
      </div>
      {message && <p role="status" className="text-muted-foreground">{message}</p>}
    </form>
  </SettingsSection>;
}

const analysisLabels: Record<AnalysisMode, string> = { saver: "Resource saver", balanced: "Balanced", performance: "High performance" };

export function MediaAnalysisPreferences() {
  const [savedMode, setSavedMode] = useState<AnalysisMode>(getAnalysisMode);
  const [mode, setMode] = useState(savedMode);
  const [message, setMessage] = useState("");

  function save(event: FormEvent) {
    event.preventDefault();
    try {
      saveAnalysisMode(mode); setSavedMode(mode);
      setMessage("Analysis settings saved. Applies to new plugin runs.");
    } catch (error) { setMessage(`Could not save settings: ${String(error)}`); }
  }

  return <SettingsSection title="Media analysis performance" description="GPU batching and CPU workers for CLIP and face detection." icon={Gauge}
    status={mode !== savedMode ? "Unsaved changes" : analysisLabels[savedMode]}>
    <form onSubmit={save} className="grid gap-3">
      <label className="grid grid-cols-[minmax(0,13rem)_minmax(0,12rem)] items-center gap-2">CLIP and YuNet processing
        <select aria-label="Media analysis mode" className="h-8 min-w-0 rounded-sm border bg-background px-2" value={mode} onChange={event => setMode(event.target.value as AnalysisMode)}>
          {Object.entries(analysisLabels).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select>
      </label>
      <p className="text-muted-foreground">CLIP uses your NVIDIA GPU when available; YuNet runs on CPU. High performance uses up to 16 CPU workers and batches of 64 images, Balanced up to 8 workers and batches of 32, and Resource saver up to 2 workers and batches of 8. Larger CLIP models and limited GPU memory automatically use smaller batches. Face detection resolution and confidence stay the same in every mode.</p>
      <div className="flex flex-wrap gap-2 border-t pt-2">
        <Button size="sm" type="submit">Apply analysis settings</Button>
        <Button size="sm" variant="outline" type="button" onClick={() => setMode("balanced")}>Restore defaults</Button>
      </div>
      {message && <p role="status" className="text-muted-foreground">{message}</p>}
    </form>
  </SettingsSection>;
}
