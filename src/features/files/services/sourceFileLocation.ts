import { fileLocationUrl } from "./fileLocation";

export type FileLocationTarget = { path: string; member?: string; label: string; url: string };
function object(value: unknown): Record<string, unknown> | undefined {
  if (typeof value === "string" && /^[\[{]/.test(value.trim())) { try { value = JSON.parse(value) as unknown; } catch { return; } }
  return value !== null && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : undefined;
}
function text(value: unknown) { return typeof value === "string" && value.trim() ? value : undefined; }

/** Follow explicit source provenance; never infer archive ancestry from cache paths. */
export function sourceFileLocations(evidence: unknown, fallback?: string): FileLocationTarget[] {
  const result: FileLocationTarget[] = [];
  const add = (path: string, member?: string) => {
    if (!member && !path.startsWith("zip://")) {
      const marker = path.indexOf("!/");
      if (marker > 0) { member = path.slice(marker + 2); path = path.slice(0, marker); }
    }
    if (member) member = member.replace(/\\/g, "/");
    const url = fileLocationUrl(path, member);
    if (!result.some(item => item.url === url)) result.push({ path, member, label: member ? `${path}!/${member}` : path, url });
  };
  const visit = (value: unknown, depth = 0) => {
    if (depth > 8 || result.length >= 100) return;
    if (typeof value === "string" && /^[\[{]/.test(value.trim())) { try { visit(JSON.parse(value) as unknown, depth + 1); } catch { /* Partial indexed chunks retain the source-file fallback. */ } return; }
    if (Array.isArray(value)) { value.slice(0, 100).forEach(item => visit(item, depth + 1)); return; }
    const record = object(value);
    if (!record) return;
    const provenance = object(record.provenance);
    const path = text(provenance?.archivePath) ?? text(record.archivePath);
    const member = text(provenance?.archiveMember) ?? text(record.archiveMember);
    if (path && member) { add(path, member); return; }
    if (member && text(record.filePath)) { add(record.filePath as string, member); return; }
    const before = result.length;
    visit(record.sources, depth + 1);
    visit(record.source, depth + 1);
    visit(record.provenance, depth + 1);
    if (result.length === before) {
      const file = text(record.filePath) ?? path ?? text(record.source);
      if (file) add(file);
    }
  };
  visit(evidence);
  if (!result.length && fallback?.trim()) add(fallback);
  const key = (path: string) => /^[a-z]:/i.test(path) ? path.replace(/\\/g,"/").toLowerCase() : path;
  return result.filter(item => item.member || !result.some(other => other.member && key(other.path) === key(item.path)));
}

export function indexedSourceLocations(hit: { source: string; body: string; stage: string }) {
  if (hit.stage === "2") return sourceFileLocations(undefined, hit.source);
  const raw = hit.body.trim();
  const newline = raw.indexOf("\n");
  const body = /^[\[{]/.test(raw) ? raw : newline >= 0 ? raw.slice(newline + 1).trim() : "";
  try { return sourceFileLocations(JSON.parse(body) as unknown, hit.source); } catch { return sourceFileLocations(undefined, hit.source); }
}

export function indexedArtifactId(hit: { stage: string; group: string }): string | undefined {
  if (hit.stage !== "1" || !hit.group.startsWith("1:")) return;
  return hit.group.slice(2).replace(/:\d+$/, "") || undefined;
}
