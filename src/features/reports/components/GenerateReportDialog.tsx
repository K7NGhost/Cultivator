import { useState } from "react";
import { FileCode2, LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { CaseRecord } from "@/features/cases";
import { REPORT_SECTIONS, type ReportCatalog, type ReportRequest, type ReportSection } from "../types";

export function GenerateReportDialog({ caseRecord, catalog, busy, error, onClose, onGenerate }: {
  caseRecord: CaseRecord; catalog: ReportCatalog; busy: boolean; error: string;
  onClose: () => void; onGenerate: (request: ReportRequest, openAfter: boolean) => Promise<void>;
}) {
  const [title, setTitle] = useState(`${caseRecord.name} — Examination report`);
  const [examiner, setExaminer] = useState(caseRecord.examiner);
  const [notes, setNotes] = useState("");
  // Non-pertinent categories (0 and 4) are classified to be excluded, so they start unselected.
  const [mediaCategories, setMediaCategories] = useState(() => catalog.mediaClassifications.filter((option) => option.count > 0 && option.value !== 0 && option.value !== 4).map((option) => option.value));
  const [artifactTags, setArtifactTags] = useState(() => catalog.artifactTags.filter((tag) => tag.count > 0).map((tag) => tag.name));
  const [sections, setSections] = useState<ReportSection[]>(() => [
    "caseInformation",
    ...(artifactTags.length ? ["artifacts" as const] : []),
    ...(mediaCategories.length ? ["media" as const] : []),
  ]);
  const [mapSelectionIds, setMapSelectionIds] = useState(() => (catalog.mapSelections ?? []).map(item => item.id));
  const [mapBasemap, setMapBasemap] = useState<"satellite" | "streets" | "offline" | "saved-satellite" | "saved-streets">("saved-satellite");
  const includeSatellite = mapBasemap === "satellite" || mapBasemap === "saved-satellite";
  const [includeMap, setIncludeMap] = useState(false);
  const needsPoints = ["mapPoints", "dronePoints"].some(section => sections.includes(section as ReportSection) && !(catalog.mapSelections ?? []).some(item => mapSelectionIds.includes(item.id) && item.kind === (section === "mapPoints" ? "map" : "drone")));
  const [openAfter, setOpenAfter] = useState(true);
  const needsCategories = sections.includes("media") && !mediaCategories.length;
  const needsTags = sections.includes("artifacts") && !artifactTags.length;
  const valid = !!title.trim() && sections.length > 0 && !needsCategories && !needsTags && !needsPoints;
  const invalidReason = !title.trim() ? "Enter a report title." : !sections.length ? "Select at least one report section."
    : needsPoints ? "Select a saved point selection for each included map section. Save a date range on the Map page first."
    : needsTags ? "Choose at least one artifact tag to export, or clear Tagged artifact records."
    : "Choose at least one media classification to export, or clear Classified media.";

  return <Dialog open onOpenChange={(open) => { if (!open && !busy) onClose(); }}>
    <DialogContent className="flex max-h-[90vh] flex-col gap-0 overflow-hidden p-0 sm:max-w-3xl" showCloseButton={!busy}
      onInteractOutside={(event) => { if (busy) event.preventDefault(); }} onEscapeKeyDown={(event) => { if (busy) event.preventDefault(); }}>
      <DialogHeader className="shrink-0 border-b px-4 py-3">
        <DialogTitle className="flex items-center gap-2 text-sm"><FileCode2 className="size-4" />Generate HTML report</DialogTitle>
        <DialogDescription className="text-xs">Choose the saved case data to include. The report opens offline in a browser and can be printed.</DialogDescription>
      </DialogHeader>
      <form className="flex min-h-0 flex-1 flex-col" onSubmit={(event) => {
        event.preventDefault();
        if (valid && !busy) void onGenerate({
          mapSelectionIds, mapBasemap, includeMap: includeMap && (sections.includes("mapPoints") || sections.includes("dronePoints")), includeSatellite: includeMap && includeSatellite && (sections.includes("mapPoints") || sections.includes("dronePoints")),
          title: title.trim(), examiner: examiner.trim(), notes, sections,
          mediaCategories: sections.includes("media") ? mediaCategories : [],
          artifactTags: sections.includes("artifacts") ? artifactTags : [],
        }, openAfter);
      }}>
        <fieldset disabled={busy} className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-3 text-xs">
          <div className="grid grid-cols-[minmax(0,2fr)_minmax(0,1fr)] gap-3">
            <label className="space-y-1">Report title<Input className="h-8 text-xs" aria-label="Report title" value={title} onChange={(event) => setTitle(event.target.value)} maxLength={200} required /></label>
            <label className="space-y-1">Prepared by<Input className="h-8 text-xs" aria-label="Report examiner" value={examiner} onChange={(event) => setExaminer(event.target.value)} maxLength={200} /></label>
          </div>
          <section aria-label="Report sections" className="rounded-sm border">
            <div className="flex items-center justify-between border-b bg-muted/30 px-2 py-1"><h3 className="font-semibold">Include in report</h3><div className="flex gap-1">
              <Button type="button" variant="ghost" size="sm" className="h-6 px-2 text-xs" onClick={() => setSections(REPORT_SECTIONS.map((section) => section.id))}>All</Button>
              <Button type="button" variant="ghost" size="sm" className="h-6 px-2 text-xs" onClick={() => setSections([])}>None</Button>
            </div></div>
            <div className="divide-y">{REPORT_SECTIONS.map((section) => {
              const count = catalog.sections.find((item) => item.section === section.id)?.rows ?? 0;
              const included = sections.includes(section.id);
              return <div key={section.id}>
                <label className="flex cursor-pointer items-start gap-2 px-3 py-2">
                  <Checkbox className="mt-0.5" checked={included} aria-label={`Include ${section.label}`} onCheckedChange={(checked) => setSections((current) => checked ? [...current, section.id] : current.filter((id) => id !== section.id))} />
                  <span className="min-w-0 flex-1"><span className="font-medium">{section.label}</span><span className="mt-0.5 block text-[11px] text-muted-foreground">{section.description}</span></span>
                  <span className="shrink-0 text-[11px] text-muted-foreground">{count.toLocaleString()} {section.unit}</span>
                </label>
                {included && (section.id === "mapPoints" || section.id === "dronePoints") && <ChoiceList label={section.id === "mapPoints" ? "Map selections" : "Drone selections"} emptyText="Save a date range on the Map page first."
                  options={(catalog.mapSelections ?? []).filter(item => item.kind === (section.id === "mapPoints" ? "map" : "drone")).map(item => ({ key: item.id, label: item.name, count: item.points }))}
                  selected={mapSelectionIds.filter(id => (catalog.mapSelections ?? []).some(item => item.id === id && item.kind === (section.id === "mapPoints" ? "map" : "drone")))} onChange={next => setMapSelectionIds(current => [...current.filter(id => !(catalog.mapSelections ?? []).some(item => item.id === id && item.kind === (section.id === "mapPoints" ? "map" : "drone"))), ...next.filter(id => (catalog.mapSelections ?? []).some(item => item.id === id && item.kind === (section.id === "mapPoints" ? "map" : "drone")))])} />}
                {included && section.id === "artifacts" && <ChoiceList label="Artifact tags to export" emptyText="No artifact rows are tagged yet. Tag rows on the Artifacts page to export them."
                  options={catalog.artifactTags.map((tag) => ({ key: tag.name, label: tag.name, count: tag.count }))}
                  selected={artifactTags} onChange={setArtifactTags} />}
                {included && section.id === "media" && <ChoiceList label="Media classifications to export" emptyText="No classifications are defined."
                  options={catalog.mediaClassifications.map((option) => ({ key: option.value, label: option.value <= 4 ? `${option.value} · ${option.label}` : option.label, count: option.count, color: option.color }))}
                  selected={mediaCategories} onChange={setMediaCategories} />}
              </div>;
            })}</div>
          </section>
          {(sections.includes("mapPoints") || sections.includes("dronePoints")) && <label className="flex items-center gap-2"><Checkbox checked={includeMap} onCheckedChange={checked => setIncludeMap(checked === true)} />Include a map alongside point tables</label>}
          {includeMap && (sections.includes("mapPoints") || sections.includes("dronePoints")) && <div className="space-y-1 pl-6">
            <label className="flex items-center gap-2">Basemap<select aria-label="Report map basemap" className="select select-xs w-auto rounded-sm border-border bg-background" value={mapBasemap} onChange={event => setMapBasemap(event.target.value as typeof mapBasemap)}><option value="satellite">Satellite (online imagery)</option><option value="streets">Streets (online basemap)</option><option value="saved-satellite">Saved satellite basemap (offline)</option><option value="saved-streets">Saved street basemap (offline)</option><option value="offline">Points only (no basemap)</option></select></label>
            <p className="text-[11px] text-muted-foreground">Saved basemaps capture the selected area during generation and work offline in the MapLibre viewer. Internet is needed to create them. You can zoom and pan within the saved coverage; additional areas or higher-resolution imagery are not included. Online basemaps load tiles while viewing. Points only displays evidence without a basemap.</p>
          </div>}
          <label className="block space-y-1">Examiner notes<textarea className="textarea block min-h-20 w-full rounded-sm border-border bg-background p-2 text-xs" aria-label="Report notes" placeholder="Scope, observations, or examination notes to include…" value={notes} onChange={(event) => setNotes(event.target.value)} maxLength={20000} /></label>
          <label className="flex cursor-pointer items-center gap-2"><Checkbox checked={openAfter} onCheckedChange={(checked) => setOpenAfter(checked === true)} />Open report in browser when finished</label>
          <p className="text-[11px] text-muted-foreground">Keep the report and its media/maps folders together when copying it. Covers every datasource in the case. Saved in this case’s reports folder. Classified media is copied into the report’s media folder with a SHA-256 of each copy; other evidence files are referenced, not copied. Stored hashes are included as recorded.</p>
        </fieldset>
        <div className="shrink-0 border-t px-4 py-2">
          {error && <p role="alert" className="mb-2 text-xs text-destructive">{error}</p>}
          {!valid && <p className="mb-2 text-xs text-muted-foreground">{invalidReason}</p>}
          <DialogFooter className="gap-2">
            <Button type="button" variant="outline" size="sm" className="h-8 text-xs" disabled={busy} onClick={onClose}>Cancel</Button>
            <Button type="submit" size="sm" className="h-8 text-xs" disabled={!valid || busy}>{busy ? <LoaderCircle className="size-3.5 animate-spin" /> : <FileCode2 className="size-3.5" />}{busy ? "Generating report…" : "Generate report"}</Button>
          </DialogFooter>
        </div>
      </form>
    </DialogContent>
  </Dialog>;
}

function ChoiceList<K extends string | number>({ label, emptyText, options, selected, onChange }: {
  label: string; emptyText: string;
  options: ReadonlyArray<{ key: K; label: string; count: number; color?: string }>;
  selected: K[]; onChange: (next: K[]) => void;
}) {
  const withEntries = options.filter((option) => option.count > 0);
  return <div role="group" aria-label={label} className="mx-3 mb-2 ml-9 rounded-sm border bg-muted/15">
    <div className="flex items-center gap-2 border-b px-2 py-1">
      <span className="text-[11px] font-medium">{label}</span>
      <span className="text-[11px] text-muted-foreground">{selected.length} selected</span>
      <div className="ml-auto flex gap-1">
        <Button type="button" variant="ghost" size="sm" className="h-5 px-1.5 text-[11px]" disabled={!withEntries.length} onClick={() => onChange(withEntries.map((option) => option.key))}>All</Button>
        <Button type="button" variant="ghost" size="sm" className="h-5 px-1.5 text-[11px]" onClick={() => onChange([])}>None</Button>
      </div>
    </div>
    {options.length ? <div className="max-h-40 divide-y overflow-y-auto">{options.map((option) => <label key={option.key} className={`flex cursor-pointer items-center gap-2 px-2 py-1 ${option.count ? "" : "opacity-60"}`}>
      <Checkbox checked={selected.includes(option.key)} aria-label={`Export ${option.label}`} onCheckedChange={(checked) => onChange(checked ? [...selected, option.key] : selected.filter((key) => key !== option.key))} />
      {option.color && <span className="size-2.5 shrink-0 rounded-full" style={{ backgroundColor: option.color }} aria-hidden="true" />}
      <span className="min-w-0 flex-1 truncate" title={option.label}>{option.label}</span>
      <span className="shrink-0 text-[11px] text-muted-foreground">{option.count.toLocaleString()}</span>
    </label>)}</div> : <p className="px-2 py-1.5 text-[11px] text-muted-foreground">{emptyText}</p>}
  </div>;
}
