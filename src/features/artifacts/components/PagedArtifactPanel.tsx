import { useEffect, useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useTimeZone } from "@/features/settings/timeZoneSettings";
import { artifactModelsByKind } from "../model/artifactModels";
import type { ArtifactModelDefinition, CustomTableColumn, StoredArtifactRecord } from "../model/types";
import { formatArtifactTableCell } from "../utils/artifactTableFormatting";
import { ArtifactValue } from "./ArtifactValue";
import { readableArtifactValue } from "../utils/readableArtifactValue";
import { ArtifactRowDetails } from "./ArtifactRowDetails";
import { ArtifactDataPreview } from "./ArtifactDataPreview";
import { ArtifactRowContextMenu, ArtifactRowTagButton, ArtifactTableTagButton } from "./ArtifactRowTagMenu";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { useArtifactTableTags } from "../hooks/useArtifactTableTags";
import { ArtifactRowTagDialog } from "./ArtifactRowTagDialog";
import { useArtifactRowTags } from "../hooks/useArtifactRowTags";
import { useArtifactDetailTab } from "../hooks/useArtifactDetailTab";
import { subscribeArtifactTagChanges } from "../services/artifactTagRepository";
import { useArtifactRowFilters } from "../hooks/useArtifactRowFilters";
import { ArtifactRowFilters } from "./ArtifactRowFilters";
import { activeColumnFilter, artifactQueryActive } from "../utils/artifactRowFilters";

type ViewRow = { key: string; values: Record<string, unknown>; occurrenceCount: number; primarySourceIndex: number };
type Page = { viewKey: string; name: string; columns: CustomTableColumn[]; rows: ViewRow[]; total: number; unfilteredTotal: number; totalOccurrences: number;
  offset: number; nextOffset: number; shortened: boolean };
type PayloadPage = { text: string; total: number; offset: number; nextOffset: number };
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);
const models: ReadonlyMap<string, ArtifactModelDefinition> = artifactModelsByKind;

function PayloadViewer({ databasePath, artifact, pluginName, datasourceName }: {
  databasePath: string; artifact: StoredArtifactRecord; pluginName?: string; datasourceName?: string;
}) {
  const timeZone = useTimeZone();
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<PayloadPage | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let disposed = false; setPage(null); setError("");
    void invoke<PayloadPage>("artifact_payload_page", { caseDatabasePath: databasePath, artifactId: artifact.id, offset })
      .then((value) => { if (!disposed) setPage(value); }).catch((error: unknown) => { if (!disposed) setError(errorText(error)); });
    return () => { disposed = true; };
  }, [databasePath, artifact.id, offset]);
  return <div className="flex min-h-0 flex-1 flex-col">
    <div className="shrink-0 space-y-1 border-b p-2 text-xs select-text">
      <div>{artifact.label} · {artifact.resultKind}</div><div className="break-all">{artifact.filePath}</div>
      <div className="break-all">Plugin: {pluginName ?? artifact.pluginId} · Datasource: {datasourceName ?? artifact.datasourceId}</div>
      <div>Created: {formatArtifactTableCell(artifact.createdAt, { key: "createdAt", label: "Created", format: "datetime", timestampUnit: "milliseconds" }, timeZone)}</div>
      <div className="break-all">Job: {artifact.jobId}</div>
      <div>Original JSON{page ? ` · characters ${(page.offset + 1).toLocaleString()}–${page.nextOffset.toLocaleString()} of ${page.total.toLocaleString()}` : ""}</div>
    </div>
    {error && <p role="alert" className="p-2 text-xs text-destructive">{error}</p>}
    <pre className="min-h-0 flex-1 overflow-auto whitespace-pre-wrap break-all p-2 text-[11px] select-text">{page?.text ?? (!error ? "Loading original JSON…" : "")}</pre>
    <div className="flex shrink-0 justify-end gap-2 border-t p-2">
      <Button size="sm" variant="outline" disabled={!page || offset === 0} onClick={() => setOffset(Math.max(0, offset - 32768))}>Previous JSON page</Button>
      <Button size="sm" variant="outline" disabled={!page || page.nextOffset >= page.total} onClick={() => setOffset(page!.nextOffset)}>Next JSON page</Button>
    </div>
  </div>;
}

function RowSources({ databasePath, viewKey, row, sources, onSelect }: {
  databasePath: string; viewKey: string; row: ViewRow; sources: StoredArtifactRecord[]; onSelect: (artifact: StoredArtifactRecord) => void;
}) {
  const [offset, setOffset] = useState(0);
  const [result, setResult] = useState<{ total: number; items: { sourceIndex: number; count: number }[] } | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let disposed = false; setResult(null);
    void invoke<typeof result>("artifact_row_sources", { caseDatabasePath: databasePath, viewKey, rowKey: row.key, offset })
      .then((value) => { if (!disposed) setResult(value); }).catch((error: unknown) => { if (!disposed) setError(errorText(error)); });
    return () => { disposed = true; };
  }, [databasePath, viewKey, row.key, offset]);
  return <div className="max-h-52 shrink-0 overflow-auto border-t p-2 text-xs" aria-label="Row sources">
    <p>{row.occurrenceCount.toLocaleString()} occurrences{result ? ` · ${result.total.toLocaleString()} sources` : ""}</p>
    {error && <p role="alert">{error}</p>}
    {result?.items.map((item) => {
      const artifact = sources[item.sourceIndex];
      return artifact && <button key={item.sourceIndex} className="block w-full truncate py-1 text-left underline" title={artifact.filePath}
        onClick={() => onSelect(artifact)}>{artifact.filePath || artifact.label} · {item.count} occurrences</button>;
    })}
    {result && result.total > 100 && <div className="flex gap-2">
      <Button size="sm" variant="outline" disabled={!offset} onClick={() => setOffset(offset - 100)}>Previous sources</Button>
      <Button size="sm" variant="outline" disabled={offset + 100 >= result.total} onClick={() => setOffset(offset + 100)}>Next sources</Button>
    </div>}
  </div>;
}

export function PagedArtifactPanel({ databasePath, revision, artifact, artifacts, onSelect, pluginName, datasourceName, taggedOnly = false }: {
  databasePath: string; revision: string; artifact: StoredArtifactRecord; artifacts: StoredArtifactRecord[];
  onSelect: (artifact: StoredArtifactRecord) => void;
  pluginName?: string; datasourceName?: string;
  taggedOnly?: boolean;
}) {
  const timeZone = useTimeZone();
  const [mode, setMode] = useState<"all" | "selected">("all");
  const [tab, setTab] = useArtifactDetailTab();
  const [sourceQuery, setSourceQuery] = useState("");
  const [sourceOffset, setSourceOffset] = useState(0);
  const [offset, setOffset] = useState(0);
  const [previousOffsets, setPreviousOffsets] = useState<number[]>([]);
  const [sort, setSort] = useState({ key: "", descending: false });
  const [page, setPage] = useState<Page | null>(null);
  const [loading, setLoading] = useState(false);
  const [viewReady, setViewReady] = useState(false);
  const viewContext = useRef("");
  const [error, setError] = useState("");
  const [selectedRowKey, setSelectedRowKey] = useState("");
  const [detailsOpen, setDetailsOpen] = useState(false);
  const selectRow = (key: string) => { setSelectedRowKey(key); setDetailsOpen(true); };
  const [retry, setRetry] = useState(0);
  const [tagTarget, setTagTarget] = useState<{ row: ViewRow; viewKey: string } | null>(null);
  const isMap = artifact.resultKind === "map_layer";
  const selected = useMemo(() => mode === "all" ? artifacts : [artifact], [artifacts, artifact, mode]);
  const ids = useMemo(() => selected.map((item) => item.id), [selected]);
  const idsKey = JSON.stringify(ids);
  const filters = useArtifactRowFilters(`${databasePath}:${idsKey}:${revision}`);
  const appliedQuery = useMemo(() => ({ query: filters.applied.query.trim(), columnFilters: filters.applied.columnFilters.filter(activeColumnFilter) }), [filters.applied]);
  const filterKey = JSON.stringify(appliedQuery);
  const filtered = artifactQueryActive(filters.applied);
  const updating = loading || filters.pending;
  const rowTags = useArtifactRowTags(databasePath, page?.viewKey ?? "", page?.rows.map((row) => row.key) ?? [], !updating && tab === "table" && !!page);
  const tableTags = useArtifactTableTags(databasePath, page?.viewKey ?? "", appliedQuery, !updating && tab === "table" && !!page);
  const [tableTagCustom, setTableTagCustom] = useState(false);
  const [tableTagRemoval, setTableTagRemoval] = useState<string | null>(null);
  const tableScopeLabel = tableTags.state ? `${tableTags.state.rows.toLocaleString()} ${filtered ? "matching " : ""}rows · ${tableTags.state.occurrences.toLocaleString()} occurrences` : "";
  async function assignTableTag(name: string, assigned: boolean) {
    await tableTags.assign(name, assigned);
    rowTags.refresh();
  }
  useEffect(() => { setTagTarget(null); setTableTagCustom(false); setTableTagRemoval(null); }, [databasePath, idsKey, revision, filterKey]);
  useEffect(() => subscribeArtifactTagChanges(databasePath, () => {
    if (taggedOnly) { setOffset(0); setPreviousOffsets([]); setRetry((value) => value + 1); }
  }), [databasePath, taggedOnly]);
  const requestVersion = useRef(0);
  const modelColumns = useMemo<CustomTableColumn[]>(() => (models.get(artifact.resultKind)?.fields ?? []).map((field) => ({
    key: field.key, label: field.label, format: field.type === "datetime" ? "datetime" : undefined,
  })), [artifact.resultKind]);
  useEffect(() => {
    setOffset(0); setPreviousOffsets([]); setSelectedRowKey("");
    setDetailsOpen(false);
  }, [idsKey, revision, taggedOnly, filterKey]);
  useEffect(() => { setDetailsOpen(false); setSelectedRowKey(""); }, [offset, sort.key, sort.descending]);
  useEffect(() => {
    if (isMap || tab === "properties") return;
    const version = ++requestVersion.current;
    const requestId = crypto.randomUUID();
    let disposed = false;
    const context = `${databasePath}:${idsKey}:${revision}:${taggedOnly}`;
    if (viewContext.current !== context) { setPage(null); setViewReady(false); viewContext.current = context; }
    setError(""); setLoading(true);
    let unlisten: UnlistenFn | undefined;
    const ready = listen<{ requestId: string; page: Page }>("artifact-view-preview", (event) => {
      if (!disposed && requestVersion.current === version && event.payload.requestId === requestId) setPage(event.payload.page);
    }).then((off) => { if (disposed) off(); else unlisten = off; }).catch(() => undefined);
    // Avoid indexing intermediate selections during quick keyboard navigation.
    const timer = setTimeout(() => {
      void ready.then(() => {
        if (disposed) return;
        return invoke<Page>("artifact_view_page", { caseDatabasePath: databasePath,
          request: { requestId, artifactIds: ids, revision, offset, limit: 100, sortKey: sort.key || null, descending: sort.descending, modelColumns, taggedOnly, ...appliedQuery } });
      })
        .then((value) => { if (value && !disposed && requestVersion.current === version) { setPage(value); setViewReady(true); } })
        .catch((error: unknown) => { if (!disposed && requestVersion.current === version) setError(errorText(error)); })
        .finally(() => { if (!disposed && requestVersion.current === version) setLoading(false); });
    }, 120);
    return () => { disposed = true; clearTimeout(timer); unlisten?.(); void invoke("cancel_artifact_view").catch(() => undefined); };
  }, [databasePath, idsKey, revision, offset, sort.key, sort.descending, modelColumns, isMap, tab, retry, taggedOnly, filterKey]);
  const detailRow = !updating && detailsOpen ? page?.rows.find(row => row.key === selectedRowKey) : undefined;
  const matchingSources = useMemo(() => artifacts.filter((item) => !sourceQuery || `${item.filePath} ${item.label}`.toLocaleLowerCase().includes(sourceQuery.toLocaleLowerCase())), [artifacts, sourceQuery]);
  const previewTable = useMemo(() => page ? { name: page.name, columns: page.columns, totalOccurrences: page.rows.reduce((sum, row) => sum + row.occurrenceCount, 0),
    deduplication: { mode: "group" as const }, sources: selected.map((item) => ({ artifactId: item.id, filePath: item.filePath })),
    rows: page.rows.map((row) => ({ values: row.values, occurrenceCount: row.occurrenceCount, primarySourceIndex: row.primarySourceIndex })) } : null, [page, selected]);
  return <section className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden" aria-label="Paged artifact viewer">
    <div className="flex shrink-0 flex-wrap items-center gap-2 border-b p-2 text-xs">
      <strong className="min-w-0 flex-1 truncate">{artifact.label || artifact.resultKind}</strong>
      <span className="text-muted-foreground">{timeZone}</span>
      <Tabs value={tab} onValueChange={setTab}><TabsList className="h-7"><TabsTrigger value="table">Table</TabsTrigger><TabsTrigger value="preview">Preview</TabsTrigger><TabsTrigger value="properties">Properties</TabsTrigger></TabsList></Tabs>
    </div>
    {artifacts.length > 1 && <details className="shrink-0 border-b p-2 text-xs">
      <summary className="cursor-pointer">{mode === "all" ? `All ${artifacts.length.toLocaleString()} source files` : artifact.filePath || artifact.label}</summary>
      <div className="mt-2 flex gap-2"><Button size="sm" variant={mode === "all" ? "secondary" : "outline"} onClick={() => setMode("all")}>All entries</Button>
        <input aria-label="Find artifact source" className="input input-xs min-w-0 flex-1" placeholder="Find a source file…" value={sourceQuery} onChange={(event) => { setSourceQuery(event.target.value); setSourceOffset(0); }} /></div>
      <div className="max-h-48 overflow-auto">{matchingSources.slice(sourceOffset, sourceOffset + 100).map((item) => <button key={item.id} className="block w-full truncate py-1 text-left hover:underline" title={item.filePath}
        onClick={() => { setMode("selected"); onSelect(item); }}>{item.filePath || item.label}</button>)}</div>
      {matchingSources.length > 100 && <div className="flex gap-2"><Button size="sm" disabled={!sourceOffset} onClick={() => setSourceOffset(sourceOffset - 100)}>Previous files</Button>
        <Button size="sm" disabled={sourceOffset + 100 >= matchingSources.length} onClick={() => setSourceOffset(sourceOffset + 100)}>Next files</Button></div>}
    </details>}
    {!isMap && tab !== "properties" && <ArtifactRowFilters key={filters.draft.scope} columns={page?.columns ?? modelColumns} filters={filters} disabled={!viewReady} />}
    {tab === "properties" ? <PayloadViewer key={artifact.id} databasePath={databasePath} artifact={artifact} pluginName={pluginName} datasourceName={datasourceName} />
      : isMap ? <div className="grid flex-1 place-items-center text-xs"><Link className="underline" to="/map">Open this layer in Map</Link></div>
      : error ? <div role="alert" className="p-3 text-xs text-destructive">{error}<Button className="ml-2" size="sm" onClick={() => setRetry(retry + 1)}>Retry</Button></div>
      : !page ? <div role="status" className="grid min-h-0 flex-1 place-items-center text-xs text-muted-foreground">Loading artifact rows…</div>
      : <>
        <div className="flex shrink-0 items-center gap-2 border-b px-2 py-1 text-[11px] text-muted-foreground"><div className="min-w-0 flex-1">{updating ? <span role="status">{viewReady ? "Updating artifact results…" : "Showing the first entries while the remaining entries load…"}</span> : <>{page.total.toLocaleString()}{filtered ? ` of ${(page.unfilteredTotal ?? page.total).toLocaleString()} matching` : ""} entries · {page.totalOccurrences.toLocaleString()} occurrences</>}
          {taggedOnly && <span> · Tagged rows only</span>}
          {page.shortened && <span> · Long values are shortened; open Properties to inspect the original JSON.</span>}
        </div>
          {tab === "table" && page.total > 0 && <ArtifactTableTagButton
            busy={tableTags.busy}
            title={`Tag all ${tableScopeLabel}`}
            tags={tableTags.state?.tags ?? []}
            availableTags={tableTags.state?.availableTags ?? rowTags.availableTags}
            occurrences={tableTags.state?.occurrences ?? 0}
            disabled={updating || tableTags.busy || rowTags.busy || !tableTags.ready}
            onSelect={() => undefined}
            onCustom={() => setTableTagCustom(true)}
            onToggle={(name, assigned) => {
              if (assigned) void assignTableTag(name, true).catch(() => undefined);
              else setTableTagRemoval(name);
            }} />}
        </div>
        {tableTags.error && <div role="alert" className="shrink-0 border-b p-2 text-xs text-destructive">{tableTags.error}<Button className="ml-2 h-6 text-xs" variant="outline" size="sm" disabled={tableTags.busy} onClick={tableTags.refresh}>Reload table tags</Button></div>}
        {rowTags.error && <div role="alert" className="shrink-0 border-b p-2 text-xs text-destructive">{rowTags.error}<Button className="ml-2 h-6 text-xs" variant="outline" size="sm" disabled={rowTags.busy} onClick={rowTags.refresh}>Reload tags</Button></div>}
        <div className="flex min-h-0 min-w-0 flex-1 overflow-hidden">
        {tab === "preview" ? previewTable && <ArtifactDataPreview table={previewTable} sourceArtifacts={selected} pageOnly selectedRowIndex={page.rows.findIndex((row) => row.key === selectedRowKey)} onSelectRow={(index) => setSelectedRowKey(page.rows[index]?.key ?? "")} fallback={<div className="min-h-0 flex-1 overflow-auto p-3 text-xs"><p className="mb-3 text-muted-foreground">Selected entry on this page</p>
      <dl className="space-y-2">{page.columns.map((column) => { const row=page.rows.find((row) => row.key === selectedRowKey) ?? page.rows[0];
        return row && <div key={column.key}><dt className="font-medium text-muted-foreground">{column.label}</dt><dd className="whitespace-pre-wrap break-words select-text"><ArtifactValue value={row.values[column.key]} column={column} timeZone={timeZone} label={column.key.toLowerCase() === "sources" ? "Source" : "Entry"} /></dd></div>;
      })}</dl></div>} />
        : <div className="min-h-0 flex-1 overflow-auto" aria-busy={updating}><table className="min-w-full border-collapse text-left text-xs" aria-label="Artifact entries">
          <thead className="sticky top-0 bg-background"><tr>{page.columns.map((column) => <th key={column.key} className="max-w-72 border-b p-2" aria-sort={!loading && sort.key === column.key ? sort.descending ? "descending" : "ascending" : "none"}>
            <button type="button" disabled={updating} onClick={() => { setSort({ key: column.key, descending: sort.key === column.key && !sort.descending }); setOffset(0); setPreviousOffsets([]); }}>{column.label}{!updating && sort.key === column.key ? sort.descending ? " ↓" : " ↑" : ""}</button>
          </th>)}<th className="border-b p-2" title="Right-click a row or use its tag button">Row tags</th><th className="border-b p-2">Sources</th></tr></thead>
          <tbody>{page.rows.map((row) => {
            const tags = rowTags.tags[row.key] ?? [];
            const actions = { tags, availableTags: rowTags.availableTags, occurrences: row.occurrenceCount, disabled: updating || rowTags.busy || !rowTags.ready,
              onSelect: () => selectRow(row.key), onCustom: () => setTagTarget({ row, viewKey: page.viewKey }),
              onToggle: (name: string, assigned: boolean) => { void rowTags.assign(row.key, name, assigned).catch(() => undefined); } };
            return <ArtifactRowContextMenu key={row.key} {...actions}><tr aria-selected={selectedRowKey === row.key} tabIndex={updating ? -1 : 0} onKeyDown={event => { if (event.target === event.currentTarget && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); if (!updating) selectRow(row.key); } }} onClick={() => { if (!updating) selectRow(row.key); }} onContextMenu={() => { if (!updating) selectRow(row.key); }} className={`border-b hover:bg-muted/30 ${selectedRowKey === row.key ? "bg-primary/10" : ""}`}>{page.columns.map((column) => <td key={column.key} className="max-w-72 truncate p-2 align-top select-text" title={readableArtifactValue(row.values[column.key], column, timeZone) + (column.format ? `\nRaw: ${readableArtifactValue(row.values[column.key])}` : "")}>
            {readableArtifactValue(row.values[column.key], column, timeZone) || "–"}</td>)}
            <td className="p-2 align-top"><div className="flex items-start gap-1"><div className="flex max-w-48 flex-wrap gap-1">{tags.map((tag) => <span key={tag.name} className="max-w-40 truncate rounded-sm border bg-primary/10 px-1.5 py-0.5 text-[10px]" title={`${tag.name} · ${tag.occurrences} of ${row.occurrenceCount} occurrences`}>{tag.name}{tag.occurrences < row.occurrenceCount ? ` (${tag.occurrences}/${row.occurrenceCount})` : ""}</span>)}</div><ArtifactRowTagButton {...actions} /></div></td>
            <td className="p-2 align-top"><button className="whitespace-nowrap underline" disabled={updating} onClick={event => { event.stopPropagation(); selectRow(row.key); }}>{updating ? "Loading sources…" : `${row.occurrenceCount.toLocaleString()} occurrences`}</button></td>
          </tr></ArtifactRowContextMenu>;
          })}</tbody></table>{!page.rows.length && <p className="p-3 text-xs text-muted-foreground">{filtered ? "No rows match the current search and column filters." : taggedOnly ? "No tagged entries in this artifact." : "No entries in this artifact."}</p>}</div>}
        {tab === "table" && detailRow && <ArtifactRowDetails databasePath={databasePath} sourceArtifactId={selected[detailRow.primarySourceIndex]?.id} columns={page.columns} values={detailRow.values} timeZone={timeZone} occurrences={detailRow.occurrenceCount} source={selected[detailRow.primarySourceIndex]?.filePath} rowNumber={page.offset + page.rows.indexOf(detailRow) + 1} onClose={() => setDetailsOpen(false)} shortened={page.shortened} onOriginal={() => { const origin=selected[detailRow.primarySourceIndex]; if(origin) onSelect(origin); setTab("properties"); }}>
          <RowSources key={`${page.viewKey}:${detailRow.key}`} databasePath={databasePath} viewKey={page.viewKey} row={detailRow} sources={selected} onSelect={item => { onSelect(item); setTab("properties"); }} />
        </ArtifactRowDetails>}
        </div>
        <div className="flex shrink-0 items-center justify-between gap-2 border-t p-2 text-xs">
          <span>{updating ? viewReady ? "Updating results…" : `${page.rows.length} entries shown · loading remaining entries` : page.total ? `${(page.offset + 1).toLocaleString()}–${page.nextOffset.toLocaleString()} of ${page.total.toLocaleString()}` : "0 entries"}</span>
          <div className="flex gap-2"><Button variant="outline" size="sm" disabled={updating || !previousOffsets.length} onClick={() => { setOffset(previousOffsets[previousOffsets.length - 1]); setPreviousOffsets(previousOffsets.slice(0, -1)); }}>Previous entries</Button>
            <Button variant="outline" size="sm" disabled={updating || page.nextOffset >= page.total} onClick={() => { setPreviousOffsets([...previousOffsets, offset]); setOffset(page.nextOffset); }}>Next entries</Button></div>
        </div>
      </>}
    {tableTagCustom && <ArtifactRowTagDialog occurrences={tableTags.state?.occurrences ?? 0} availableTags={tableTags.state?.availableTags ?? rowTags.availableTags} busy={tableTags.busy}
      title="Tag entire table" description={`Applies the tag to all ${tableScopeLabel}${filtered ? " that match the current search and filters" : " in this table"}.`}
      onClose={() => setTableTagCustom(false)} onSave={async (name) => { await assignTableTag(name, true); setTableTagCustom(false); }} />}
    {tableTagRemoval && <Dialog open onOpenChange={(open) => { if (!open && !tableTags.busy) setTableTagRemoval(null); }}>
      <DialogContent className="sm:max-w-sm" showCloseButton={!tableTags.busy}>
        <DialogHeader><DialogTitle className="text-sm">Remove tag from table</DialogTitle>
          <DialogDescription className="text-xs">Remove “{tableTagRemoval}” from all {tableScopeLabel}{filtered ? " that match the current search and filters" : " in this table"}? Tags on rows outside this table are kept.</DialogDescription></DialogHeader>
        {tableTags.error && <p role="alert" className="text-xs text-destructive">{tableTags.error}</p>}
        <DialogFooter><Button type="button" variant="outline" size="sm" disabled={tableTags.busy} onClick={() => setTableTagRemoval(null)}>Cancel</Button>
          <Button type="button" variant="destructive" size="sm" disabled={tableTags.busy} onClick={() => { void assignTableTag(tableTagRemoval, false).then(() => setTableTagRemoval(null)).catch(() => undefined); }}>{tableTags.busy ? "Removing…" : "Remove tag"}</Button></DialogFooter>
      </DialogContent>
    </Dialog>}
    {tagTarget && <ArtifactRowTagDialog occurrences={tagTarget.row.occurrenceCount} availableTags={rowTags.availableTags} busy={rowTags.busy} onClose={() => setTagTarget(null)} onSave={async (name) => {
      if (tagTarget.viewKey !== page?.viewKey) throw new Error("The artifact view changed. Select its row again.");
      await rowTags.assign(tagTarget.row.key, name, true); setTagTarget(null);
    }} />}
  </section>;
}
