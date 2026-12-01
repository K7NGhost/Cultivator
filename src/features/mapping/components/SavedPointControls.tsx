import { BookmarkPlus, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { useSavedPoints } from "../hooks/useSavedPoints";
import type { PointSnapshot } from "../services/savedPoints";

export function SavedPointControls({ saved, current, prepare, disabled = false }: { saved: ReturnType<typeof useSavedPoints>; current: PointSnapshot; prepare?: () => Promise<PointSnapshot>; disabled?: boolean }) {
  const count = current.layers.reduce((sum, layer) => sum + layer.collection.features.length, 0);
  return <div className="shrink-0 space-y-1 border-b px-2 py-1 text-xs" aria-label="Saved map points">
    <div className="flex flex-wrap items-center gap-2">
      <label className="flex items-center gap-2">Show
        <select aria-label="Saved points filter" className="select select-xs h-7 w-auto max-w-64 rounded-sm border-border bg-background px-2" value={saved.selectedId} disabled={saved.busy} onChange={event => saved.setSelectedId(event.target.value)}>
          <option value="">Current date range</option>
          {saved.selections.map(item => <option key={item.id} value={item.id}>Saved: {item.name}</option>)}
        </select>
      </label>
      {saved.selectedId ? <>
        <span className="text-muted-foreground">Saved snapshot ({saved.snapshot?.timeZone})</span>
        <Button size="sm" variant="ghost" className="h-7 text-xs" disabled={saved.busy} onClick={() => void saved.remove()}><Trash2 className="size-3" />Remove selection</Button>
      </> : <>
        <Input aria-label="Point selection name" placeholder="Name this date range..." maxLength={200} className="h-7 w-52 text-xs" value={saved.name} onChange={event => saved.setName(event.target.value)} />
        <Button size="sm" variant="outline" className="h-7 text-xs" disabled={disabled || saved.busy || (!count && !prepare) || !saved.name.trim()} onClick={() => void saved.save(prepare ?? current)}>
          <BookmarkPlus className="size-3" />{saved.busy ? "Saving..." : prepare ? "Save date range points" : `Save ${count.toLocaleString()} points`}
        </Button>
      </>}
    </div>
    {saved.message && <p role="status" className="text-muted-foreground">{saved.message}</p>}
  </div>;
}
