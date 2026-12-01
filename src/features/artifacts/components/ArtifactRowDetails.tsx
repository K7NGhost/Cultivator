import { ArtifactSourceAction } from "@/features/files/components/ArtifactSourceAction";
import type { ReactNode } from "react";
import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import type { CustomTableColumn } from "../model/types";
import { ArtifactValue } from "./ArtifactValue";
import { artifactFieldLabel, artifactStructuredValue } from "../utils/readableArtifactValue";
import { formatArtifactTableCell } from "../utils/artifactTableFormatting";

export function ArtifactRowDetails({ columns, values, timeZone, occurrences, source, rowNumber, onClose, children, shortened = false, onOriginal, databasePath, sourceArtifactId, sourceMetadata }: {
  columns: CustomTableColumn[]; values: Record<string, unknown>; timeZone: string;
  occurrences: number; source?: string; rowNumber?: number; onClose: () => void;
  databasePath?: string; sourceArtifactId?: string; sourceMetadata?: unknown;
  children?: ReactNode; shortened?: boolean; onOriginal?: () => void;
}) {
  return <aside aria-label="Artifact row details" className="flex min-h-0 min-w-0 w-96 max-w-[55%] shrink-0 flex-col border-l bg-background" onKeyDown={event => { if (event.key === "Escape" && !event.defaultPrevented) { event.stopPropagation(); onClose(); } }}>
    <div className="flex shrink-0 items-center justify-between gap-2 border-b px-3 py-2">
      <h3 className="text-xs font-semibold">Row details{rowNumber !== undefined ? ` · ${rowNumber.toLocaleString()}` : ""}</h3>
      <Button type="button" variant="ghost" size="icon-xs" aria-label="Close row details" onClick={onClose}><X className="size-3.5" /></Button>
    </div>
    <div className="shrink-0 border-b px-3 py-2"><ArtifactSourceAction databasePath={databasePath} artifactId={sourceArtifactId} evidence={values} fallback={source} metadata={sourceMetadata} /></div>
    <div className="min-h-0 flex-1 overflow-auto p-3 text-xs select-text">
      <div className="mb-4 space-y-1 border-b pb-3 text-[11px] text-muted-foreground">
        <p>{occurrences.toLocaleString()} {occurrences === 1 ? "occurrence" : "occurrences"}</p>
        {source && <p className="whitespace-pre-wrap break-words [overflow-wrap:anywhere]">{source}</p>}
      </div>
      {shortened && <p className="mb-3 text-[11px] text-muted-foreground">Some values on this page were shortened for performance. <button type="button" className="text-primary underline" onClick={onOriginal}>Open original properties</button> to inspect the complete payload.</p>}
      <dl className="space-y-4">{columns.map(column => {
        const value = values[column.key];
        const formatted = formatArtifactTableCell(value, column, timeZone);
        const raw = formatArtifactTableCell(value);
        const structured = artifactStructuredValue(value);
        const isStructured = structured !== null && typeof structured === "object";
        return <div key={column.key}>
          <dt className="mb-1 break-words text-[11px] font-medium text-muted-foreground">{artifactFieldLabel(column.label)}</dt>
          <dd className="whitespace-pre-wrap break-words [overflow-wrap:anywhere]"><ArtifactValue value={value} column={column} timeZone={timeZone} label={column.key.toLowerCase() === "sources" ? "Source" : "Entry"} /></dd>
          {!isStructured && formatted !== raw && <dd className="mt-1 whitespace-pre-wrap break-words text-[10px] text-muted-foreground [overflow-wrap:anywhere]">Raw: {raw}</dd>}
        </div>;
      })}</dl>
    </div>
    {children}
  </aside>;
}
