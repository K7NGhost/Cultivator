import type { CustomTableColumn } from "../model/types";
import { formatArtifactTableCell } from "./artifactTableFormatting";

/** Decode containers stored as JSON text, leaving ordinary evidence text intact. */
export function artifactStructuredValue(value: unknown): unknown {
  if (typeof value !== "string") return value;
  const text = value.trim();
  if (!((text.startsWith("[") && text.endsWith("]")) || (text.startsWith("{") && text.endsWith("}")))) return value;
  try { return JSON.parse(text) as unknown; } catch { return value; }
}
export function artifactFieldLabel(key: string): string {
  const words = key.replace(/([A-Z]+)([A-Z][a-z])/g, "$1 $2").replace(/([a-z0-9])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ").trim();
  return (words.charAt(0).toUpperCase() + words.slice(1)).replace(/\b[Ii]d\b/g, "ID");
}
export function readableArtifactValue(value: unknown, column?: CustomTableColumn, timeZone = "UTC", depth = 0): string {
  const data = artifactStructuredValue(value);
  if (data === null || data === undefined || data === "") return "–";
  if (typeof data !== "object") return formatArtifactTableCell(data, column, timeZone) || "–";
  if (depth >= 8) return "Nested details (open row details to explore)";
  if (Array.isArray(data)) return data.length ? data.map((entry, index) => {
    const text = readableArtifactValue(entry, undefined, timeZone, depth + 1);
    return entry !== null && typeof artifactStructuredValue(entry) === "object" ? `Entry ${index + 1}\n${text}` : text;
  }).join("\n") : "–";
  const fields = Object.entries(data);
  return fields.length ? fields.map(([key, entry]) => `${artifactFieldLabel(key)}: ${readableArtifactValue(entry, undefined, timeZone, depth + 1)}`).join("\n") : "–";
}
