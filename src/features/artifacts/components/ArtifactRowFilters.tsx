import { useId, useState } from "react";
import { Filter, Search, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { CustomTableColumn } from "../model/types";
import type { ArtifactRowFilterControlsState } from "../hooks/useArtifactRowFilters";
import { ARTIFACT_FILTER_OPERATORS, activeColumnFilter, artifactQueryActive, filterNeedsValue, type ArtifactFilterOperator } from "../utils/artifactRowFilters";

export function ArtifactRowFilters({ columns, filters, disabled = false }: {
  columns: CustomTableColumn[]; filters: ArtifactRowFilterControlsState; disabled?: boolean;
}) {
  const [expanded, setExpanded] = useState(false);
  const inputId = useId();
  const count = filters.draft.columnFilters.filter(activeColumnFilter).length;
  return <div className="shrink-0 border-b text-xs" aria-label="Artifact row filters">
    <div className="flex flex-wrap items-center gap-2 p-2">
      <Search className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <Input aria-label="Search artifact rows" placeholder="Search this artifact…" className="h-7 min-w-40 flex-1 text-xs" maxLength={4096} disabled={disabled} value={filters.draft.query} onChange={event => filters.setQuery(event.target.value)} />
      <Button type="button" size="xs" variant={expanded || count ? "secondary" : "outline"} aria-expanded={expanded} disabled={!columns.length} onClick={() => setExpanded(!expanded)}><Filter className="size-3" />Column filters{count ? ` (${count})` : ""}</Button>
      <Button type="button" size="xs" variant="ghost" disabled={disabled || !artifactQueryActive(filters.draft)} onClick={filters.clear}>Clear all</Button>
    </div>
    {expanded && <div className="max-h-64 space-y-2 overflow-auto border-t bg-muted/10 p-2">
      <p className="text-[11px] text-muted-foreground">All column filters must match. Search uses stored values, including original timestamps.</p>
      {columns.map((column, index) => {
        const filter = filters.draft.columnFilters.find(item => item.key === column.key) ?? { key: column.key, operator: "contains" as const, value: "" };
        return <div key={column.key} className="grid grid-cols-[minmax(6rem,1fr)_minmax(7rem,0.8fr)_minmax(8rem,1.5fr)_1.5rem] items-center gap-2">
          <label className="truncate font-medium" title={column.label} htmlFor={`${inputId}-${index}`}>{column.label}</label>
          <select aria-label={`Filter operator for ${column.label}`} className="h-7 min-w-0 rounded-sm border bg-background px-1 text-[11px]" disabled={disabled} value={filter.operator} onChange={event => filters.setColumn({ ...filter, operator: event.target.value as ArtifactFilterOperator })}>
            {ARTIFACT_FILTER_OPERATORS.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
          <Input id={`${inputId}-${index}`} aria-label={`Filter ${column.label}`} className="h-7 min-w-0 text-xs" placeholder={filterNeedsValue(filter.operator) ? "Filter value…" : "No value needed"} maxLength={4096} disabled={disabled || !filterNeedsValue(filter.operator)} value={filter.value} onChange={event => filters.setColumn({ ...filter, value: event.target.value })} />
          <Button type="button" size="icon-xs" variant="ghost" aria-label={`Clear filter for ${column.label}`} disabled={disabled || !activeColumnFilter(filter)} onClick={() => filters.clearColumn(column.key)}><X className="size-3" /></Button>
        </div>;
      })}
    </div>}
  </div>;
}
