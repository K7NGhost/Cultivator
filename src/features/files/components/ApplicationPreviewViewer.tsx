import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { ChevronLeft, ChevronRight, Database, LoaderCircle, Video, Volume2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import type { EvidenceDirectoryEntry } from "@/features/evidence";
import { cn } from "@/lib/utils";
import { HtmlFileViewer } from "./HtmlFileViewer";

export type FileFormatPreview = {
  kind: string;
  label: string;
  mediaPath?: string | null;
  details: Array<{
    label: string;
    value: string;
  }>;
};

type ApplicationPreviewViewerProps = {
  filePreview: FileFormatPreview | null;
  isLoading: boolean;
  selectedEntry: EvidenceDirectoryEntry | null;
};

type SqliteTableSummary = {
  name: string;
  tableType: string;
  rowCount: number;
};

type SqliteTableRows = {
  columns: string[];
  rows: unknown[][];
  totalRows: number;
};

export function ApplicationPreviewViewer({
  filePreview,
  isLoading,
  selectedEntry,
}: ApplicationPreviewViewerProps) {
  if (isLoading) {
    return <div className="p-2 text-xs text-muted-foreground">Loading file viewer...</div>;
  }

  if (!filePreview) {
    return (
      <div className="p-2 text-xs text-muted-foreground">
        {selectedEntry?.kind === "directory"
          ? "Select a file to inspect its format."
          : "No format-specific viewer is available for this file."}
      </div>
    );
  }

  if (filePreview.kind === "sqlite" && selectedEntry?.kind === "file") {
    return <SqliteDatabaseViewer path={selectedEntry.path} metadata={filePreview} />;
  }

  if (filePreview.kind === "wav" || filePreview.kind === "caf") {
    return <AudioFileViewer key={`${filePreview.kind}:${filePreview.mediaPath}`} filePreview={filePreview} />;
  }

  if (filePreview.kind === "html" && filePreview.mediaPath) {
    return <HtmlFileViewer key={filePreview.mediaPath} path={filePreview.mediaPath} />;
  }

  if (isVideoPreview(filePreview)) {
    return <VideoFileViewer filePreview={filePreview} />;
  }

  if (filePreview.mediaPath) {
    return <ImageFileViewer filePreview={filePreview} />;
  }

  return <MetadataViewer filePreview={filePreview} />;
}

function isVideoPreview(filePreview: FileFormatPreview) {
  if (filePreview.kind === "mp4" || filePreview.kind === "m4v") {
    return true;
  }

  const extension = filePreview.mediaPath?.split(".").pop()?.toLowerCase();

  return extension === "mp4" || extension === "m4v";
}

function MetadataViewer({ filePreview }: { filePreview: FileFormatPreview }) {
  return (
    <div className="h-full min-h-0 overflow-auto p-2 text-xs">
      <div className="mb-2 flex h-7 items-center gap-2 border-b pb-2">
        <Database className="size-3.5 text-muted-foreground" aria-hidden="true" />
        <div className="font-medium">{filePreview.label}</div>
        <div className="rounded-sm border px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground">
          {filePreview.kind}
        </div>
      </div>
      <Table containerClassName="rounded-sm border" className="text-xs">
        <TableBody>
          {filePreview.details.map((detail) => (
            <TableRow key={detail.label} className="h-7">
              <TableCell className="w-40 border-r px-2 py-1 text-muted-foreground">
                {detail.label}
              </TableCell>
              <TableCell className="px-2 py-1 font-mono text-[11px]">
                {detail.value}
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}

function ImageFileViewer({ filePreview }: { filePreview: FileFormatPreview }) {
  const imageSource = filePreview.mediaPath
    ? convertFileSrc(filePreview.mediaPath)
    : "";

  return (
    <div className="grid h-full min-h-0 grid-cols-[minmax(0,1fr)_13rem] text-[11px]">
      <div className="grid min-h-0 place-items-center overflow-auto bg-muted/20 p-1.5">
        {imageSource ? (
          <img
            src={imageSource}
            alt={filePreview.label}
            className="max-h-full max-w-full object-contain"
            draggable={false}
          />
        ) : (
          <div className="text-muted-foreground">No image preview available.</div>
        )}
      </div>
      <MetadataSidebar filePreview={filePreview} />
    </div>
  );
}

function VideoFileViewer({ filePreview }: { filePreview: FileFormatPreview }) {
  const videoSource = filePreview.mediaPath
    ? convertFileSrc(filePreview.mediaPath)
    : "";

  return (
    <div className="grid h-full min-h-0 grid-cols-[minmax(0,1fr)_13rem] text-[11px]">
      <div className="grid min-h-0 place-items-center overflow-hidden bg-black p-1.5">
        {videoSource ? (
          <video
            src={videoSource}
            className="max-h-full max-w-full bg-black"
            controls
            playsInline
            preload="metadata"
          />
        ) : (
          <div className="text-muted-foreground">No video preview available.</div>
        )}
      </div>
      <MetadataSidebar filePreview={filePreview} icon="video" />
    </div>
  );
}

function AudioFileViewer({ filePreview }: { filePreview: FileFormatPreview }) {
  const audio = useRef<HTMLAudioElement>(null);
  const [failed, setFailed] = useState(false);
  const [preparedSource, setPreparedSource] = useState("");
  const [preparationError, setPreparationError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const needsPreparation = filePreview.kind === "caf";
  const source = needsPreparation ? preparedSource : filePreview.mediaPath ? convertFileSrc(filePreview.mediaPath) : "";
  useEffect(() => {
    if (!needsPreparation || !filePreview.mediaPath) return;
    let current = true, finished = false;
    const requestId = crypto.randomUUID();
    setPreparedSource(""); setPreparationError(null); setFailed(false);
    const timer = window.setTimeout(() => {
      if (!current) return;
      current = false;
      setPreparationError("Audio preview preparation timed out. Retry to load it again.");
      void invoke("cancel_audio_preview", { requestId }).catch(() => {});
    }, 150_000);
    void invoke<string>("prepare_audio_preview", { path: filePreview.mediaPath, requestId }).then(path => {
      if (current) setPreparedSource(convertFileSrc(path));
    }).catch((error: unknown) => {
      if (current) setPreparationError(error instanceof Error ? error.message : String(error));
    }).finally(() => { finished = true; window.clearTimeout(timer); });
    return () => {
      current = false;
      window.clearTimeout(timer);
      if (!finished) void invoke("cancel_audio_preview", { requestId }).catch(() => {});
    };
  }, [needsPreparation, filePreview.mediaPath, attempt]);
  useEffect(() => {
    const player = audio.current;
    if (player && source && player.getAttribute("src") !== source) {
      player.src = source;
      player.load();
    }
    return () => { player?.pause(); player?.removeAttribute("src"); player?.load(); };
  }, [source]);

  return <div className="grid h-full min-h-0 grid-cols-[minmax(0,1fr)_13rem] text-[11px]">
    <div className="flex min-h-0 flex-col items-center justify-center gap-3 overflow-auto bg-muted/20 p-4">
      <Volume2 className="size-8 shrink-0 text-muted-foreground" aria-hidden="true" />
      {source ? <>
        <audio key={source} ref={audio} src={source} controls preload="metadata" aria-label={`${filePreview.kind.toUpperCase()} audio playback`} className="w-full max-w-lg"
          onError={() => setFailed(true)} onLoadedMetadata={() => setFailed(false)} />
        {failed && <div role="alert" className="space-y-2 text-center text-xs text-muted-foreground">
          <p>This {filePreview.kind.toUpperCase()} file could not be played. Its audio encoding may be unsupported or the file may be unavailable.</p>
          <Button size="xs" variant="outline" onClick={() => { setFailed(false); audio.current?.load(); }}>Retry</Button>
        </div>}
        {needsPreparation && <p className="text-center text-[11px] text-muted-foreground">Playback uses a separate WAV preview. The original CAF file is unchanged.</p>}
      </> : preparationError ? <div role="alert" className="space-y-2 text-center text-xs text-muted-foreground"><p>{preparationError}</p><Button size="xs" variant="outline" onClick={() => setAttempt(value => value + 1)}>Retry</Button></div>
        : needsPreparation && filePreview.mediaPath ? <div role="status" className="flex items-center gap-2 text-muted-foreground"><LoaderCircle className="size-4 animate-spin" />Preparing CAF audio preview...</div>
        : <p className="text-muted-foreground">No audio preview available.</p>}
    </div>
    <MetadataSidebar filePreview={filePreview} icon="audio" />
  </div>;
}

function MetadataSidebar({
  filePreview,
  icon = "database",
}: {
  filePreview: FileFormatPreview;
  icon?: "database" | "video" | "audio";
}) {
  const Icon = icon === "video" ? Video : icon === "audio" ? Volume2 : Database;

  return (
    <aside className="min-h-0 overflow-auto border-l">
      <div className="flex h-6 items-center gap-1.5 border-b px-1.5">
        <Icon className="size-3 text-muted-foreground" aria-hidden="true" />
        <span className="truncate font-medium">{filePreview.label}</span>
      </div>
      <Table containerClassName="border-0" className="text-[11px]">
        <TableBody>
          {filePreview.details.map((detail) => (
            <TableRow key={detail.label} className="h-6">
              <TableCell className="w-20 border-r px-1.5 py-0.5 text-muted-foreground">
                {detail.label}
              </TableCell>
              <TableCell className="px-1.5 py-0.5 font-mono text-[10px]">
                {detail.value}
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </aside>
  );
}

function SqliteDatabaseViewer({
  path,
  metadata,
}: {
  path: string;
  metadata: FileFormatPreview;
}) {
  const [tables, setTables] = useState<SqliteTableSummary[]>([]);
  const [selectedTable, setSelectedTable] = useState("");
  const [tableRows, setTableRows] = useState<SqliteTableRows | null>(null);
  const [offset, setOffset] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [isTablesLoading, setIsTablesLoading] = useState(false);
  const [isRowsLoading, setIsRowsLoading] = useState(false);
  const pageSize = 100;

  useEffect(() => {
    let isCurrent = true;

    setIsTablesLoading(true);
    setError(null);
    setTables([]);
    setSelectedTable("");
    setTableRows(null);
    setOffset(0);

    invoke<SqliteTableSummary[]>("list_sqlite_tables", { path })
      .then((nextTables) => {
        if (!isCurrent) {
          return;
        }

        setTables(nextTables);
        setSelectedTable(nextTables[0]?.name ?? "");
      })
      .catch((caughtError) => {
        if (!isCurrent) {
          return;
        }

        setError(caughtError instanceof Error ? caughtError.message : String(caughtError));
      })
      .finally(() => {
        if (isCurrent) {
          setIsTablesLoading(false);
        }
      });

    return () => {
      isCurrent = false;
    };
  }, [path]);

  useEffect(() => {
    if (!selectedTable) {
      setTableRows(null);
      return;
    }

    let isCurrent = true;

    setIsRowsLoading(true);
    setError(null);

    invoke<SqliteTableRows>("read_sqlite_table_rows", {
      path,
      table: selectedTable,
      limit: pageSize,
      offset,
    })
      .then((nextRows) => {
        if (isCurrent) {
          setTableRows(nextRows);
        }
      })
      .catch((caughtError) => {
        if (!isCurrent) {
          return;
        }

        setError(caughtError instanceof Error ? caughtError.message : String(caughtError));
        setTableRows(null);
      })
      .finally(() => {
        if (isCurrent) {
          setIsRowsLoading(false);
        }
      });

    return () => {
      isCurrent = false;
    };
  }, [offset, path, selectedTable]);

  const selectedSummary = tables.find((table) => table.name === selectedTable);
  const canGoPrevious = offset > 0;
  const canGoNext = Boolean(tableRows && offset + pageSize < tableRows.totalRows);

  return (
    <div className="flex h-full min-h-0 min-w-0 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-2 border-b bg-muted/20 px-2 text-xs">
        <Database className="size-3.5 text-muted-foreground" aria-hidden="true" />
        <span className="font-medium">{metadata.label}</span>
        <span className="text-muted-foreground">{tables.length} tables</span>
        {error && <span className="truncate text-destructive">{error}</span>}
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-[15rem_minmax(0,1fr)]">
        <aside className="min-h-0 border-r">
          <div className="flex h-7 items-center border-b px-2 text-[11px] font-medium uppercase text-muted-foreground">
            Tables
          </div>
          <div className="h-[calc(100%-1.75rem)] overflow-auto p-1">
            {tables.map((table) => (
              <button
                key={table.name}
                type="button"
                className={cn(
                  "flex h-7 w-full items-center justify-between gap-2 rounded-sm px-2 text-left text-xs hover:bg-accent",
                  selectedTable === table.name && "bg-accent",
                )}
                onClick={() => {
                  setSelectedTable(table.name);
                  setOffset(0);
                }}
              >
                <span className="min-w-0 truncate">{table.name}</span>
                <span className="shrink-0 text-[11px] text-muted-foreground">
                  {table.rowCount.toLocaleString()}
                </span>
              </button>
            ))}
            {tables.length === 0 && (
              <div className="px-2 py-2 text-xs text-muted-foreground">
                {isTablesLoading ? "Loading tables..." : "No user tables found."}
              </div>
            )}
          </div>
        </aside>

        <section className="flex min-h-0 min-w-0 flex-col">
          <div className="flex h-8 shrink-0 items-center justify-between gap-2 border-b px-2 text-xs">
            <div className="min-w-0 truncate">
              {selectedSummary
                ? `${selectedSummary.name} (${selectedSummary.tableType})`
                : "Select a table"}
            </div>
            <div className="flex items-center gap-1">
              <span className="text-[11px] text-muted-foreground">
                {tableRows
                  ? `${offset + 1}-${Math.min(
                      offset + pageSize,
                      tableRows.totalRows,
                    )} of ${tableRows.totalRows.toLocaleString()}`
                  : "0 rows"}
              </span>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="h-6 w-6"
                disabled={!canGoPrevious || isRowsLoading}
                onClick={() => setOffset((current) => Math.max(0, current - pageSize))}
              >
                <ChevronLeft className="size-3.5" aria-hidden="true" />
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="h-6 w-6"
                disabled={!canGoNext || isRowsLoading}
                onClick={() => setOffset((current) => current + pageSize)}
              >
                <ChevronRight className="size-3.5" aria-hidden="true" />
              </Button>
            </div>
          </div>

          <SqliteRowsTable tableRows={tableRows} isLoading={isRowsLoading} />
        </section>
      </div>
    </div>
  );
}

function SqliteRowsTable({
  tableRows,
  isLoading,
}: {
  tableRows: SqliteTableRows | null;
  isLoading: boolean;
}) {
  if (!tableRows) {
    return (
      <div className="p-2 text-xs text-muted-foreground">
        {isLoading ? "Loading rows..." : "Select a table to browse rows."}
      </div>
    );
  }

  if (tableRows.columns.length === 0) {
    return (
      <div className="p-2 text-xs text-muted-foreground">
        {isLoading ? "Loading rows..." : "This table has no visible columns."}
      </div>
    );
  }

  return (
    <Table
      containerClassName="min-h-0 flex-1 overflow-auto"
      className="min-w-full table-fixed text-xs"
    >
      <TableHeader className="sticky top-0 z-10 bg-background">
        <TableRow className="h-7 hover:bg-transparent">
          {tableRows.columns.map((column) => (
            <TableHead
              key={column}
              className="h-7 w-48 border-r px-2 py-1 text-[11px] last:border-r-0"
              title={column}
            >
              <span className="block truncate">{column}</span>
            </TableHead>
          ))}
        </TableRow>
      </TableHeader>
      <TableBody>
        {tableRows.rows.map((row, rowIndex) => (
          <TableRow key={rowIndex} className="h-7">
            {tableRows.columns.map((column, columnIndex) => {
              const value = formatSqliteCell(row[columnIndex]);

              return (
                <TableCell
                  key={column}
                  className="border-r px-2 py-1 text-[11px] last:border-r-0"
                  title={value}
                >
                  <span className="block truncate">{value || "NULL"}</span>
                </TableCell>
              );
            })}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

function formatSqliteCell(value: unknown) {
  if (value === null || value === undefined) {
    return "";
  }

  if (
    typeof value === "string" ||
    typeof value === "number" ||
    typeof value === "boolean"
  ) {
    return String(value);
  }

  return JSON.stringify(value);
}
