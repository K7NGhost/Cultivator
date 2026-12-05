/** Sections new reports can include. */
export type ReportSection = "caseInformation" | "discovery" | "artifacts" | "media" | "mapPoints" | "dronePoints";
/** Retired sections that may still appear in older saved reports. */
type LegacyReportSection = "evidenceSources" | "timeline" | "processingLog";
export type SavedReportSection = ReportSection | LegacyReportSection;
export type ReportRequest = {
  title: string; examiner: string; notes: string; sections: ReportSection[];
  /** Media classification values (Project VIC 0–4, custom 5+) whose files are exported. */
  mediaCategories: number[];
  /** Artifact row tags whose tagged rows are exported. */
  artifactTags: string[];
  mapSelectionIds?: string[];
  includeMap?: boolean;
  includeSatellite?: boolean;
  satelliteMaps?: SatelliteMapImage[];
  mapBasemap?: "satellite" | "streets" | "offline" | "saved-satellite" | "saved-streets";
  interactiveMaps?: InteractiveReportMap[];
};
export type InteractiveReportMap = { section: "mapPoints" | "dronePoints"; selectionDigests: { id: string; sha256: string }[]; html: string };
export type SatelliteMapImage = { selectionId: string; layerId: string; snapshotSha256: string; capturedAt: string; bounds?: [number,number,number,number]; png: number[] };
export type SectionCount = { section: SavedReportSection; rows: number };
export type ReportRecord = {
  id: string; title: string; examiner: string; createdAt: string; sections: SavedReportSection[];
  datasourceIds: string[]; mediaCategories: number[]; artifactTags: string[]; mediaFiles: number;
  mapSelectionIds?: string[]; includeMap?: boolean; includeSatellite?: boolean; mapViewer?: string;
  counts: SectionCount[]; sizeBytes: number; sha256: string; path: string;
};
export type ReportDatasource = { id: string; name: string; sourceType: string; path: string };
export type MediaClassificationOption = { value: number; label: string; color: string; count: number };
export type ArtifactTagOption = { name: string; count: number };
export type MapSelectionOption = { id: string; name: string; kind: "map" | "drone"; points: number };
export type ReportCatalog = {
  mapSelections?: MapSelectionOption[];
  datasources: ReportDatasource[]; sections: SectionCount[];
  mediaClassifications: MediaClassificationOption[]; artifactTags: ArtifactTagOption[];
};
export type ReportLibrary = { reports: ReportRecord[]; warnings: string[] };

export const REPORT_SECTIONS: ReadonlyArray<{ id: ReportSection; label: string; description: string; unit: string }> = [
  { id: "caseInformation", label: "Case information", description: "Case name, reference number, examiner and description.", unit: "case" },
  { id: "discovery", label: "Discovery observations and hypotheses", description: "Source references, deterministic ranking observations, unverified hypotheses and extraction review states. Acceptance is kept separate from semantic validation.", unit: "candidates" },
  { id: "artifacts", label: "Tagged artifact records", description: "Only rows you tagged on the Artifacts page, filtered by the tags chosen below.", unit: "tagged rows" },
  { id: "mapPoints", label: "Saved map points", description: "Examiner-saved date ranges from the general map, with source references and coordinates.", unit: "points" },
  { id: "dronePoints", label: "Saved drone points", description: "Examiner-saved flight points and their telemetry.", unit: "points" },
  { id: "media", label: "Classified media", description: "Only files with the classifications chosen below. Copies are saved in the report's media folder and linked from the tables.", unit: "classified files" },
];

const LEGACY_LABELS: Record<LegacyReportSection, string> = {
  evidenceSources: "Evidence sources", timeline: "Timeline events", processingLog: "Processing history and logs",
};

export function sectionLabel(section: SavedReportSection) {
  return REPORT_SECTIONS.find((item) => item.id === section)?.label ?? LEGACY_LABELS[section as LegacyReportSection] ?? section;
}
export function reportSize(bytes: number) { return bytes < 1024 ? `${bytes} B` : bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`; }
