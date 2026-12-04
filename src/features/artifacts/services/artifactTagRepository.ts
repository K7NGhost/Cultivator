import { invoke } from "@tauri-apps/api/core";
import type { ArtifactColumnFilter } from "../utils/artifactRowFilters";

export type ArtifactRowTag = { name: string; occurrences: number };
export type ArtifactRowTags = { rows: Record<string, ArtifactRowTag[]>; availableTags: string[] };
export type ArtifactTableTags = { rows: number; occurrences: number; tags: ArtifactRowTag[]; availableTags: string[] };
export type ArtifactTableScope = { query: string; columnFilters: ArtifactColumnFilter[] };
export type TaggedArtifactSummary = { artifactId: string; entryCount: number };
const changeEvent = "cultivator:artifact-row-tags-changed";

export function subscribeArtifactTagChanges(databasePath: string, listener: () => void) {
  const handle = (event: Event) => {
    if ((event as CustomEvent<{ databasePath: string }>).detail.databasePath === databasePath) listener();
  };
  window.addEventListener(changeEvent, handle);
  return () => window.removeEventListener(changeEvent, handle);
}

export function loadTaggedArtifactCatalog(caseDatabasePath: string) {
  return invoke<TaggedArtifactSummary[]>("tagged_artifact_catalog", { caseDatabasePath });
}

export function loadArtifactRowTags(caseDatabasePath: string, viewKey: string, rowKeys: string[]) {
  return invoke<ArtifactRowTags>("artifact_row_tags", { caseDatabasePath, viewKey, rowKeys });
}

/** Tag state across every row of the current table, limited to the active search and column filters. */
export function loadArtifactTableTags(caseDatabasePath: string, viewKey: string, scope: ArtifactTableScope) {
  return invoke<ArtifactTableTags>("artifact_table_tags", { caseDatabasePath, viewKey, ...scope });
}

export async function setArtifactTableTag(caseDatabasePath: string, viewKey: string, scope: ArtifactTableScope, tagName: string, assigned: boolean) {
  const result = await invoke<ArtifactTableTags>("set_artifact_table_tag", { caseDatabasePath, viewKey, ...scope, tagName, assigned });
  window.dispatchEvent(new CustomEvent(changeEvent, { detail: { databasePath: caseDatabasePath } }));
  return result;
}

export async function setArtifactRowTag(caseDatabasePath: string, viewKey: string, rowKey: string, tagName: string, assigned: boolean) {
  const result = await invoke<ArtifactRowTags>("set_artifact_row_tag", { caseDatabasePath, viewKey, rowKey, tagName, assigned });
  window.dispatchEvent(new CustomEvent(changeEvent, { detail: { databasePath: caseDatabasePath } }));
  return result;
}
