import type { CustomTableColumn } from "../model/types";
import { artifactFieldLabel, artifactStructuredValue, readableArtifactValue } from "../utils/readableArtifactValue";

/** Structured evidence stays selectable text, never HTML or a JSON code block. */
export function ArtifactValue({ value, column, timeZone = "UTC", label = "Entry", depth = 0 }: {
  value: unknown; column?: CustomTableColumn; timeZone?: string; label?: string; depth?: number;
}) {
  const data = artifactStructuredValue(value);
  if (data === null || typeof data !== "object") return <span className="whitespace-pre-wrap break-words [overflow-wrap:anywhere]">{readableArtifactValue(data, column, timeZone)}</span>;
  if (Array.isArray(data)) return data.length ? <ul className="space-y-2">{data.map((entry, index) => <li key={index} className={entry !== null && typeof artifactStructuredValue(entry) === "object" ? "rounded-sm border p-2" : "whitespace-pre-wrap break-words [overflow-wrap:anywhere]"}>
    {entry !== null && typeof artifactStructuredValue(entry) === "object" && <p className="mb-2 text-[11px] font-medium text-muted-foreground">{label} {index + 1}</p>}
    <ArtifactValue value={entry} timeZone={timeZone} depth={depth + 1} />
  </li>)}</ul> : <span>–</span>;
  const fields = Object.entries(data);
  return fields.length ? <dl className="space-y-2">{fields.map(([key, entry]) => {
    const name = artifactFieldLabel(key);
    const structured = artifactStructuredValue(entry);
    const nested = structured !== null && typeof structured === "object" && Object.keys(structured).length > 0;
    return <div key={key}>{nested && depth > 0 ? <details className="rounded-sm border px-2 py-1.5">
      <summary className="cursor-pointer text-[11px] font-medium text-muted-foreground">{name}</summary>
      <div className="mt-2"><ArtifactValue value={entry} timeZone={timeZone} label={name === "Sources" ? "Source" : "Entry"} depth={depth + 1} /></div>
    </details> : <><dt className="text-[11px] text-muted-foreground">{name}</dt><dd className="mt-0.5"><ArtifactValue value={entry} timeZone={timeZone} depth={depth + 1} /></dd></>}</div>;
  })}</dl> : <span>–</span>;
}
