import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { CheckCircle2, Files, FolderOpen, Play, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "react-toastify";
import { cn } from "@/lib/utils";

import { Button } from "@/components/ui/button";
import {
  Stepper,
  StepperContent,
  StepperIndicator,
  StepperItem,
  StepperNav,
  StepperPanel,
  StepperTrigger,
  StepperDescription,
  StepperSeparator,
  StepperTitle,
} from "@/components/reui/stepper";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import type { CaseRecord } from "@/features/cases";
import {
  createDataSource,
} from "../services/dataSourceRepository";
import type {
  DataSourceType,
} from "../model/types";
import { DatasourcePluginPicker, useDatasourcePluginSelection, queueDatasourcePlugins } from "@/features/plugins";

type DataSourceWizardDialogProps = {
  activeCase: CaseRecord | null;
  open: boolean;
  onOpenChange: (isOpen: boolean) => void;
};

type WizardStep = 1 | 2 | 3 | 4;

const dataSourceTypes: Array<{
  type: DataSourceType;
  label: string;
  description: string;
}> = [
  {
    type: "logicalFiles",
    label: "Logical files",
    description: "Add selected folders and files from an extracted source.",
  },
  {
    type: "diskImage",
    label: "Disk image / logical acquisition",
    description: "Index supported evidence images; extract files as plugins and viewers need them.",
  },
];

const steps: Array<{ step: WizardStep; title: string; description: string }> = [
  { step: 1, title: "Name", description: "Label the datasource" },
  { step: 2, title: "Type", description: "Choose the source type" },
  { step: 3, title: "Source", description: "Select folders and files" },
  { step: 4, title: "Plugins", description: "Queue parser plugins" },
];

function normalizeSelectedPaths(selectedPaths: string | string[] | null) {
  if (!selectedPaths) {
    return [];
  }

  return Array.isArray(selectedPaths) ? selectedPaths : [selectedPaths];
}

function getPathName(path: string) {
  const normalizedPath = path.replace(/\\/g, "/");
  const pathParts = normalizedPath.split("/").filter(Boolean);
  return pathParts[pathParts.length - 1] ?? normalizedPath;
}

export function DataSourceWizardDialog({
  activeCase,
  open: isOpen,
  onOpenChange,
}: DataSourceWizardDialogProps) {
  const [step, setStep] = useState<WizardStep>(1);
  const [name, setName] = useState("");
  const [type, setType] = useState<DataSourceType>("logicalFiles");
  const [paths, setPaths] = useState<string[]>([]);
  const [partition, setPartition] = useState("");
  const [imageInfo, setImageInfo] = useState("");
  const [importId, setImportId] = useState("");
  const [importProgress, setImportProgress] = useState("Opening evidence…");
  useEffect(() => {
    if (!importId) return;
    const subscription = listen<{ datasourceId: string; files: number; bytes: number; message: string }>("evidence-import-progress", ({ payload }) => {
      if (payload.datasourceId === importId) setImportProgress(`${payload.files.toLocaleString()} files · ${(payload.bytes / 1048576).toFixed(1)} MB · ${payload.message}`);
    });
    return () => { void subscription.then((unlisten) => unlisten()); };
  }, [importId]);
  const { availablePlugins, selectedPluginIds, setSelectedPluginIds, pluginOptionValues,
    setPluginOptionValues, isPluginsLoading, pluginLoadError } = useDatasourcePluginSelection(isOpen && step === 4);
  const [error, setError] = useState<string | null>(null);
  const [isSaving, setIsSaving] = useState(false);
  const selectedPlugins = useMemo(() => {
    return availablePlugins.filter((plugin) =>
      selectedPluginIds.includes(plugin.id),
    );
  }, [availablePlugins, selectedPluginIds]);
  const canContinue =
    (step === 1 && name.trim().length > 0) ||
    step === 2 ||
    (step === 3 && paths.length > 0) ||
    step === 4;

  function resetWizard() {
    setStep(1);
    setName("");
    setType("logicalFiles");
    setPaths([]);
    setPartition("");
    setImageInfo("");
    setImportId("");
    setImportProgress("Opening evidence…");
    setPluginOptionValues({});
    setSelectedPluginIds([]);
    setError(null);
    setIsSaving(false);
  }

  function updateType(nextType: DataSourceType) {
    if (nextType !== type) { setPaths([]); setPartition(""); }
    setType(nextType);
    setSelectedPluginIds([]);
  }

  function addSelectedPaths(nextPaths: string[]) {
    setPaths((currentPaths) =>
      Array.from(new Set([...currentPaths, ...nextPaths])),
    );
  }

  async function selectFiles() {
    const selectedPaths = await open({
      directory: false,
      multiple: true,
      title: "Choose files",
    });

    const selected = normalizeSelectedPaths(selectedPaths);
    addSelectedPaths(selected);
    if (type === "diskImage" && selected.length === 1) {
      try {
        const table = await invoke<{ sector_size: number; warnings?: string[]; partitions: Array<{ index: number; name: string; is_container: boolean; sectors: number }> } | null>("inspect_evidence_image", { path: selected[0] });
        setImageInfo(table ? [
          `${table.sector_size}-byte sectors. Partitions: ${table.partitions.filter((p) => !p.is_container).map((p) => `${p.index}${p.name ? ` (${p.name})` : ""}`).join(", ")}`,
          ...(table.warnings ?? []),
        ].join("\n") : "Whole-volume image or logical acquisition; leave partition blank.");
      } catch (error) { setImageInfo(String(error)); }
    }
  }

  async function selectFolders() {
    const selectedPaths = await open({
      directory: true,
      multiple: true,
      title: "Choose folders",
    });

    addSelectedPaths(normalizeSelectedPaths(selectedPaths));
  }

  function removePath(pathToRemove: string) {
    setPaths((currentPaths) =>
      currentPaths.filter((currentPath) => currentPath !== pathToRemove),
    );
  }

  async function finishWizard() {
    setError(null);

    if (!activeCase) {
      setError("Create or select a case before adding a datasource.");
      return;
    }

    if (!name.trim()) {
      setError("Datasource name is required.");
      setStep(1);
      return;
    }

    if (paths.length === 0) {
      setError("Select at least one datasource path.");
      setStep(3);
      return;
    }

    setIsSaving(true);

    try {
      const createdDatasource = await createDataSource({
        caseDatabasePath: activeCase.databasePath,
        caseFolderPath: activeCase.folderPath,
        partition: type === "diskImage" && partition.trim() ? Number(partition) : undefined,
        onImportStarted: setImportId,
        caseId: activeCase.id,
        name,
        type,
        paths,
        plugins: selectedPlugins,
      });
      const activeCaseSnapshot = activeCase;
      if (createdDatasource.importWarnings.length > 0) {
        toast.warn(
          <div className="space-y-2">
            <p>Datasource added with import warnings.</p>
            <ul className="max-h-60 list-disc space-y-1 overflow-y-auto pl-4 break-words">
              {createdDatasource.importWarnings.map((warning, index) => (
                <li key={index}>{warning}</li>
              ))}
            </ul>
          </div>,
          { autoClose: false, closeOnClick: false },
        );
      }
      const pluginIds = createdDatasource.pluginIds;
      const pluginOptions = pluginOptionValues;
      const plugins = availablePlugins;
      resetWizard();
      onOpenChange(false);

      if (pluginIds.length > 0) {
        // Submission/monitoring failures are reported by the shared run service.
        void queueDatasourcePlugins({ activeCase: activeCaseSnapshot, datasource: createdDatasource,
          plugins, pluginIds, pluginOptions }).catch(() => {});
      }
    } catch (caughtError) {
      setError(
        caughtError instanceof Error
          ? caughtError.message
          : String(caughtError),
      );
    } finally {
      setIsSaving(false);
    }
  }

  return (
    <Dialog
      open={isOpen}
      onOpenChange={(nextOpen) => {
        if (isSaving) return;
        onOpenChange(nextOpen);

        if (!nextOpen) {
          resetWizard();
        }
      }}
    >
      <DialogContent className="max-w-[calc(100%-2rem)] gap-0 p-0 sm:max-w-7xl">
        <DialogHeader className="border-b px-3 py-2">
          <DialogTitle className="text-sm">Add Datasource</DialogTitle>
          <DialogDescription className="text-xs">
            {activeCase
              ? `Case: ${activeCase.name}`
              : "Create or select a case before adding a datasource."}
          </DialogDescription>
        </DialogHeader>

        <Stepper
          value={step}
          onValueChange={(value) => setStep(value as WizardStep)}
          orientation="vertical"
          className="grid h-[min(42rem,calc(100vh-8rem))] min-h-0 grid-cols-[18rem_minmax(0,1fr)]"
          indicators={{
            completed: <CheckCircle2 className="size-3.5" />,
          }}
        >
          <aside className="min-h-0 border-r bg-muted/30 p-4">
            <StepperNav className="w-full gap-2">
              {steps.map((wizardStep, index) => (
                <StepperItem
                  key={wizardStep.step}
                  step={wizardStep.step}
                  className="relative items-start justify-start"
                >
                  <StepperTrigger className="grid w-full grid-cols-[1.75rem_1fr] items-start gap-3 rounded-sm px-2 py-2.5 text-left hover:bg-background/70 data-[state=active]:bg-background data-[state=active]:shadow-sm">
                    <StepperIndicator className="size-7 text-xs">
                      {wizardStep.step}
                    </StepperIndicator>
                    <div className="min-w-0 pt-0.5">
                      <StepperTitle className="text-xs">
                        {wizardStep.title}
                      </StepperTitle>
                      <StepperDescription className="mt-1 text-[11px] leading-4">
                        {wizardStep.description}
                      </StepperDescription>
                    </div>
                  </StepperTrigger>
                  {index < steps.length - 1 && (
                    <StepperSeparator className="absolute left-[1.375rem] top-10 -order-1 m-0 h-4 -translate-x-1/2" />
                  )}
                </StepperItem>
              ))}
            </StepperNav>
          </aside>

          <section className="min-h-0 min-w-0 p-3">
            <div className="mb-3 flex items-center justify-between text-xs">
              <div className="font-medium">
                {steps.find((item) => item.step === step)?.title}
              </div>
              <div className="text-muted-foreground">
                Step {step} of {steps.length}
              </div>
            </div>

            {error && (
              <div className="mb-2 rounded-sm border border-destructive/40 bg-destructive/10 px-2 py-1.5 text-xs text-destructive">
                {error}
              </div>
            )}

            <StepperPanel>
              <StepperContent value={1}>
                <div className="space-y-2">
                  <div className="text-xs font-medium uppercase text-muted-foreground">
                    Datasource Name
                  </div>
                  <Input
                    className="h-8 text-xs"
                    autoFocus
                    value={name}
                    placeholder="Example: Samsung phone extraction"
                    onChange={(event) => setName(event.target.value)}
                  />
                </div>
              </StepperContent>

              <StepperContent value={2}>
                <div className="space-y-2">
                  <div className="text-xs font-medium uppercase text-muted-foreground">
                    Datasource Type
                  </div>
                  <div className="grid grid-cols-2 gap-2">
                    {dataSourceTypes.map((dataSourceType) => {
                      const isSelected = type === dataSourceType.type;

                      return (
                        <button
                          key={dataSourceType.type}
                          type="button"
                          className={cn(
                            "min-h-24 rounded-sm border p-2 text-left text-xs hover:bg-accent",
                            isSelected && "border-primary bg-accent",
                          )}
                          onClick={() => updateType(dataSourceType.type)}
                        >
                          <Files className="mb-2 size-4" aria-hidden="true" />
                          <div className="font-medium">
                            {dataSourceType.label}
                          </div>
                          <div className="mt-1 text-[11px] text-muted-foreground">
                            {dataSourceType.description}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </div>
              </StepperContent>

              <StepperContent value={3}>
                <div className="space-y-2">
                  <div className="text-xs font-medium uppercase text-muted-foreground">
                    Select Datasource
                  </div>
                  <div className="flex flex-wrap gap-1">
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      className="h-8 rounded-sm px-2 text-xs"
                      onClick={() => {
                        void selectFiles();
                      }}
                    >
                      <Files className="size-3.5" aria-hidden="true" />
                      {type === "diskImage" ? "Add images (first segment)" : "Add files"}
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      className="h-8 rounded-sm px-2 text-xs"
                      disabled={type === "diskImage"}
                      onClick={() => {
                        void selectFolders();
                      }}
                    >
                      <FolderOpen className="size-3.5" aria-hidden="true" />
                      Add folders
                    </Button>
                  </div>
                  {type === "diskImage" && (
                    <div className="space-y-2 text-xs">
                      <label htmlFor="evidence-partition">Partition number (blank for all partitions or a whole-volume image)</label>
                      <Input id="evidence-partition" type="number" min="1" step="1" value={partition}
                        onChange={(event) => setPartition(event.target.value)} />
                      <p>Import indexes the filesystem. Plugins and viewers create shared working copies only for files they need. Original evidence remains unchanged.</p>
                      {imageInfo && <p className="whitespace-pre-line break-words" role="status">{imageInfo}</p>}
                    </div>
                  )}
                  <div className="h-48 overflow-auto rounded-sm border">
                    {paths.length > 0 ? (
                      <div className="divide-y">
                        {paths.map((sourcePath) => (
                          <div
                            key={sourcePath}
                            className="grid grid-cols-[1fr_auto] items-center gap-2 px-2 py-1.5 text-xs"
                          >
                            <div className="min-w-0">
                              <div className="truncate font-medium">
                                {getPathName(sourcePath)}
                              </div>
                              <div className="truncate text-[11px] text-muted-foreground">
                                {sourcePath}
                              </div>
                            </div>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              className="size-6 rounded-sm"
                              aria-label={`Remove ${getPathName(sourcePath)}`}
                              onClick={() => removePath(sourcePath)}
                            >
                              <X className="size-3.5" aria-hidden="true" />
                            </Button>
                          </div>
                        ))}
                      </div>
                    ) : (
                      <div className="grid h-full place-items-center px-3 text-center text-xs text-muted-foreground">
                        No folders or files selected.
                      </div>
                    )}
                  </div>
                </div>
              </StepperContent>

              <StepperContent value={4} forceMount>
                <DatasourcePluginPicker
                  key={isOpen && step === 4 ? "open" : "closed"}
                  className="h-[32rem]"
                  plugins={availablePlugins}
                  selectedPluginIds={selectedPluginIds}
                  setSelectedPluginIds={setSelectedPluginIds}
                  pluginOptionValues={pluginOptionValues}
                  setPluginOptionValues={setPluginOptionValues}
                  datasourceName={name || "Untitled"}
                  sourceCount={paths.length}
                  isPluginsLoading={isPluginsLoading}
                  error={pluginLoadError}
                  disabled={isSaving}
                />
              </StepperContent>
            </StepperPanel>
          </section>
        </Stepper>

        <DialogFooter className="border-t p-2">
          {isSaving && <div className="mr-auto max-w-md truncate text-xs" role="status">{importProgress}</div>}
          {isSaving && importId && <Button type="button" variant="outline" size="xs" onClick={() => {
            void invoke("cancel_evidence_import", { datasourceId: importId });
            setImportProgress("Cancelling import…");
          }}>Cancel import</Button>}
          <Button
            type="button"
            variant="outline"
            size="xs"
            className="h-7 rounded-sm px-2 text-xs"
            disabled={step === 1 || isSaving}
            onClick={() =>
              setStep((currentStep) => (currentStep - 1) as WizardStep)
            }
          >
            Back
          </Button>
          {step < 4 ? (
            <Button
              type="button"
              size="xs"
              className="h-7 rounded-sm px-2 text-xs"
              disabled={!activeCase || !canContinue}
              onClick={() =>
                setStep((currentStep) => (currentStep + 1) as WizardStep)
              }
            >
              Next
            </Button>
          ) : (
            <Button
              type="button"
              size="xs"
              className="h-7 rounded-sm px-2 text-xs"
              disabled={!activeCase || isSaving || isPluginsLoading}
              onClick={() => {
                void finishWizard();
              }}
            >
              {selectedPlugins.length > 0 ? (
                <Play className="size-3.5" aria-hidden="true" />
              ) : (
                <CheckCircle2 className="size-3.5" aria-hidden="true" />
              )}
              {isSaving
                ? "Adding..."
                : selectedPlugins.length > 0
                  ? "Add & run plugins"
                  : "Add datasource"}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
