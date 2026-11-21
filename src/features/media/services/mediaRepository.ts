import { invoke } from "@tauri-apps/api/core";

import type { EvidenceDirectoryEntry } from "@/features/evidence";
import type { MediaGalleryResult } from "../model/types";
import type { ClassificationDefinition, VicCategory, VicFilterValue } from "../model/vicClassification";

export type FileViewMediaPage = {
  items: MediaGalleryResult["photos"];
  totalCount: number;
  offset: number;
  limit: number;
  hasNextPage: boolean;
  classificationCounts?: number[];
};

type FileViewEntriesPage = {
  entries: EvidenceDirectoryEntry[];
  totalCount: number;
  offset: number;
  limit: number;
  hasNextPage: boolean;
};

export async function listMediaGallery(
  caseDatabasePath: string,
  datasourceId?: string | null,
): Promise<MediaGalleryResult> {
  return invoke<MediaGalleryResult>("list_media_gallery", {
    caseDatabasePath,
    datasourceId,
  });
}

export async function renderMediaThumbnail(
  caseDatabasePath: string,
  sourcePath: string,
  mediaId: string,
  requestId: string,
  priority: ThumbnailPriority,
): Promise<ThumbnailResult> {
  return invoke<ThumbnailResult>("render_media_thumbnail", {
    caseDatabasePath,
    sourcePath,
    mediaId,
    requestId,
    priority,
  });
}

export type ThumbnailPriority = "visible" | "nearby" | "background";
export type ThumbnailResult = {
  path: string;
  timings: {
    inspectMs: number;
    queueMs: number; startupMs: number; decodeMs: number; resizeMs: number;
    encodeMs: number; writeMs: number; totalMs: number; cacheHit: boolean; backend: string;
  };
};

export function updateMediaThumbnail(requestId: string, priority: ThumbnailPriority | null) {
  return invoke<void>("update_media_thumbnail", { requestId, priority });
}

export type CachedThumbnailRequest = { id: string; sourcePath: string };
export type CachedThumbnailHit = { id: string; path: string };
export function readCachedMediaThumbnails(caseDatabasePath: string, requests: CachedThumbnailRequest[]) {
  return invoke<CachedThumbnailHit[]>("read_cached_media_thumbnails", { caseDatabasePath, requests });
}

export type ThumbnailPreparationStatus = {
  total: number; ready: number; pending: number; failed: number; checking: number; scanning: boolean; error: string | null;
};
export function prepareCaseThumbnails(caseDatabasePath: string, options: { retryFailed?: boolean; rescan?: boolean } = {}) {
  return invoke<ThumbnailPreparationStatus>("prepare_case_thumbnails", { caseDatabasePath, ...options });
}
export function getThumbnailPreparationStatus(caseDatabasePath: string) {
  return invoke<ThumbnailPreparationStatus>("get_thumbnail_preparation_status", { caseDatabasePath });
}

export async function listFileViewMediaPage(
  roots: string[],
  mediaType: "image" | "video",
  offset = 0,
): Promise<FileViewMediaPage> {
  const page = await invoke<FileViewEntriesPage>(
    "list_file_view_entries_page",
    {
      roots,
      viewId:
        mediaType === "image"
          ? "file-types:extension:images"
          : "file-types:extension:videos",
      offset,
      limit: 500,
    },
  );

  return {
    items: page.entries.map((entry) => ({
      id: `file-view:${mediaType}:${entry.path}`,
      mediaType,
      name: entry.name,
      path: entry.path,
      format: fileExtension(entry.name),
      size: entry.size ?? 0,
      modifiedMs: entry.modifiedMs ?? null,
      width: null,
      height: null,
      durationMs: null,
      mediaPath: entry.path,
      thumbnailPath: entry.path,
      metadata: [{ label: "Detected by", value: "File extension" }],
    })),
    totalCount: page.totalCount,
    offset: page.offset,
    limit: page.limit,
    hasNextPage: page.hasNextPage,
  };
}

function fileExtension(name: string) {
  const extension = name.match(/\.([^./\\]+)$/)?.[1];
  return extension?.toUpperCase() ?? "Unknown";
}

export type MediaVisualOptions = { skinMin: number | null; collapseSimilar: boolean; stackId: string | null };

export async function listMediaGalleryPage(
  caseDatabasePath: string, datasourceId: string,
  mediaType: "image" | "video", offset = 0, categories: VicFilterValue[] = [],
  directory: string | null = null,
  visualOptions?: MediaVisualOptions,
): Promise<FileViewMediaPage> {
  return invoke<FileViewMediaPage>("list_media_gallery_page", {
    caseDatabasePath, datasourceId, mediaType, offset, limit: 500, categories, directory, visualOptions,
  });
}

export function listClassifiedFileViewMediaPage(
  caseDatabasePath: string, roots: string[], mediaType: "image" | "video", offset = 0, categories: VicFilterValue[] = [],
  directory: string | null = null,
) {
  return invoke<FileViewMediaPage>("list_file_view_media_page", { caseDatabasePath, roots, mediaType, categories, offset, limit: 500, directory });
}

export type MediaDirectory = { path: string; imageCount: number; videoCount: number };
export function listMediaDirectories(caseDatabasePath: string, datasourceId: string, indexed: boolean) {
  return invoke<MediaDirectory[]>("list_media_directories", { caseDatabasePath, datasourceId, indexed });
}

export const MEDIA_CLASSIFICATION_CHANGED_EVENT = "cultivator-media-classification-changed";
export async function setMediaClassification(caseDatabasePath: string, sourcePath: string, category: VicCategory | null) {
  await invoke<void>("set_media_classification", { caseDatabasePath, sourcePath, category });
  if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent(MEDIA_CLASSIFICATION_CHANGED_EVENT, { detail: { caseDatabasePath, sourcePath, category } }));
}

export function listCustomClassifications(caseDatabasePath: string) {
  return invoke<ClassificationDefinition[]>("list_custom_classifications", { caseDatabasePath });
}
export function saveCustomClassification(caseDatabasePath: string, category: number | null, name: string, color: string) {
  return invoke<ClassificationDefinition>("save_custom_classification", { caseDatabasePath, category, name, color });
}
export function deleteCustomClassification(caseDatabasePath: string, category: number) {
  return invoke<void>("delete_custom_classification", { caseDatabasePath, category });
}

export async function loadMediaDetails(
  caseDatabasePath: string, datasourceId: string, sourcePath: string,
): Promise<MediaGalleryResult["photos"][number]> {
  return invoke("load_media_details", { caseDatabasePath, datasourceId, sourcePath });
}
