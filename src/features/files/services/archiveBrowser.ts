import { invoke } from "@tauri-apps/api/core";
import type { EvidenceDirectoryEntry } from "@/features/evidence";

type BrowserEntry = Pick<EvidenceDirectoryEntry, "kind" | "name" | "path">;
export const isArchiveMember = (path: string) => path.startsWith("zip://");
export const isBrowsableZip = (entry: BrowserEntry) => entry.kind === "file" && !isArchiveMember(entry.path) && /\.zip$/i.test(entry.name);
export const isBrowsableDirectory = (entry: BrowserEntry) => entry.kind === "directory" || isBrowsableZip(entry);
export const isZipDirectory = (entry: BrowserEntry) => isBrowsableZip(entry) || (entry.kind === "directory" && isArchiveMember(entry.path));
export interface ArchiveDirectoryPage { entries: EvidenceDirectoryEntry[]; totalCount: number; offset: number; limit: number; hasNextPage: boolean }
export const loadArchiveDirectory = (path: string, offset = 0) => invoke<ArchiveDirectoryPage>("zip_directory_page", { path, offset, limit: 1000 });
export function archiveSourcePath(path: string): string | null {
  if (!isArchiveMember(path)) return null;
  const encoded = path.slice(6).split("/", 1)[0];
  if (!encoded || encoded.length % 2 || !/^[0-9a-f]+$/i.test(encoded)) return null;
  return new TextDecoder().decode(Uint8Array.from(encoded.match(/../g) ?? [], pair => parseInt(pair, 16)));
}
export const prepareArchiveMember = (path: string) => invoke<string>("ensure_evidence_file", { path });
