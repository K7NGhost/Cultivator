import { useMemo, useState, type Dispatch, type SetStateAction } from "react";
import { ChevronLeft, ChevronRight, Layers, Sparkles } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { cn } from "@/lib/utils";
import type { DataSourcePluginTarget } from "@/features/datasources/model/types";
import type { PythonPlugin } from "../model/types";
import { getPluginOptionValues, type PluginOptionValues } from "../utils/pluginSelection";
import { getCategoryPlugins, getRecommendedPluginIds, pluginRecommendations, type PluginRecommendationCategory } from "../utils/pluginRecommendations";
import { PluginCategoryIcon } from "./PluginCategoryIcon";
import type { DatasourcePluginHistory } from "../services/datasourcePluginHistory";

function getPluginTargetLabel(target: PythonPlugin["target"]) {
  switch (target) {
    case "android":
      return "Android";
    case "ios":
      return "iOS";
    case "windows":
      return "Windows";
    case "macos":
      return "macOS";
    case "infotainment":
      return "Infotainment";
    case "other":
      return "Other";
  }
}

const pluginTargetFilters: Array<{
  target: DataSourcePluginTarget | "all";
  label: string;
}> = [
  { target: "all", label: "All" },
  { target: "infotainment", label: "Infotainment" },
  { target: "android", label: "Android" },
  { target: "ios", label: "iOS" },
  { target: "windows", label: "Windows" },
  { target: "macos", label: "macOS" },
  { target: "other", label: "Other" },
];

type DatasourcePluginPickerProps = {
  plugins: PythonPlugin[];
  selectedPluginIds: string[];
  setSelectedPluginIds: Dispatch<SetStateAction<string[]>>;
  pluginOptionValues: PluginOptionValues;
  setPluginOptionValues: Dispatch<SetStateAction<PluginOptionValues>>;
  datasourceName: string;
  sourceCount: number;
  isPluginsLoading: boolean;
  error: string | null;
  disabled?: boolean;
  className?: string;
  runHistory?: DatasourcePluginHistory;
  isHistoryLoading?: boolean;
  historyError?: string | null;
};

export function DatasourcePluginPicker({ plugins, selectedPluginIds, setSelectedPluginIds,
  pluginOptionValues, setPluginOptionValues, datasourceName, sourceCount, isPluginsLoading,
  error, disabled = false, className, runHistory = {}, isHistoryLoading = false, historyError }: DatasourcePluginPickerProps) {
  const [pluginFilter, setPluginFilter] = useState("");
  const [pluginTargetFilter, setPluginTargetFilter] = useState<DataSourcePluginTarget | "all">("all");
  const [activePluginId, setActivePluginId] = useState("");
  const [view, setView] = useState<PluginRecommendationCategory | "all" | "selected" | null>(null);
  const recommendation = pluginRecommendations.find((profile) => profile.id === view);
  const recommendedIds = recommendation ? getRecommendedPluginIds(plugins, recommendation.id) : [];
  const categoryPlugins = useMemo(() => {
    if (view === "selected") return plugins.filter((plugin) => selectedPluginIds.includes(plugin.id));
    return view && view !== "all" ? getCategoryPlugins(plugins, view) : plugins;
  }, [plugins, view, selectedPluginIds]);
  const visiblePlugins = useMemo(() => {
    const query = pluginFilter.trim().toLowerCase();
    const recommended = recommendation ? getRecommendedPluginIds(plugins, recommendation.id) : [];
    return categoryPlugins.filter((plugin) =>
      (pluginTargetFilter === "all" || plugin.target === pluginTargetFilter) &&
      (!query || [plugin.name, plugin.type, plugin.description, plugin.id, getPluginTargetLabel(plugin.target)]
        .some((value) => value.toLowerCase().includes(query))))
      .sort((a, b) => {
        const first = recommended.indexOf(a.id);
        const second = recommended.indexOf(b.id);
        return (first === -1 ? recommended.length : first) - (second === -1 ? recommended.length : second) || a.name.localeCompare(b.name);
      });
  }, [categoryPlugins, plugins, pluginFilter, pluginTargetFilter, recommendation]);
  const activePlugin = visiblePlugins.find((plugin) => plugin.id === activePluginId) ?? visiblePlugins[0] ?? null;
  const activeHistory = activePlugin ? runHistory[activePlugin.id] : undefined;
  function openView(next: NonNullable<typeof view>) {
    setView(next);
    setPluginFilter("");
    setPluginTargetFilter("all");
    setActivePluginId("");
  }
  function togglePlugin(plugin: PythonPlugin, selected: boolean) {
    setSelectedPluginIds((ids) => selected ? Array.from(new Set([...ids, plugin.id])) : ids.filter((id) => id !== plugin.id));
  }
  function backToRecommendations() {
    setSelectedPluginIds([]);
    setPluginOptionValues(getPluginOptionValues(plugins));
    setView(null);
  }
  return (
    <fieldset
      disabled={disabled || isPluginsLoading}
      aria-label="Datasource plugins"
      aria-busy={isPluginsLoading}
      className={cn("flex h-full min-h-0 min-w-0 flex-col gap-3", className)}
    >
      {isHistoryLoading && <p role="status" className="text-[11px] text-muted-foreground">Checking previous plugin runs...</p>}
      {historyError && <p role="status" className="text-[11px] text-muted-foreground">{historyError}</p>}
      {view === null ? (
        <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto">
          <div className="flex items-start justify-between gap-3">
            <div>
              <h3 className="flex items-center gap-2 text-sm font-medium"><Sparkles className="size-4 text-primary" aria-hidden="true" />Recommended plugins</h3>
              <p className="mt-1 text-xs text-muted-foreground">Choose an evidence category to review its recommended plugins.</p>
            </div>
            <Badge variant="secondary" className="shrink-0">{selectedPluginIds.length} selected</Badge>
          </div>
          {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
          {isPluginsLoading && <p role="status" className="text-xs text-muted-foreground">Loading plugins...</p>}
          <div className="grid grid-cols-[repeat(auto-fit,minmax(10rem,1fr))] gap-3">
            {pluginRecommendations.map((profile) => {
              const available = getCategoryPlugins(plugins, profile.id);
              const selectedCount = available.filter((plugin) => selectedPluginIds.includes(plugin.id)).length;
              const previouslyRunCount = available.filter(plugin => runHistory[plugin.id]?.completedRuns > 0).length;
              return (
                <button
                  key={profile.id}
                  type="button"
                  aria-label={`Browse ${profile.label} plugins`}
                  disabled={Boolean(error) || available.length === 0}
                  onClick={() => openView(profile.id)}
                  className={cn("group flex aspect-square min-w-0 flex-col items-center justify-center gap-2 rounded-lg border bg-card p-3 text-center transition-colors hover:border-primary/50 hover:bg-accent/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50", selectedCount > 0 && "border-primary/40 bg-primary/5")}
                >
                  <PluginCategoryIcon category={profile.id} className="size-10 shrink-0 text-primary" />
                  <span className="text-sm font-semibold">{profile.label}</span>
                  <span className="min-h-9 text-[11px] leading-relaxed text-muted-foreground">{profile.description}</span>
                  <span className="flex items-center gap-1 text-[10px] text-muted-foreground">
                    {selectedCount > 0 ? `${selectedCount} selected` : `${available.length} available`}
                    <ChevronRight className="size-3" aria-hidden="true" />
                  </span>
                  {previouslyRunCount > 0 && <Badge variant="outline" className="text-[10px]">{previouslyRunCount} previously run</Badge>}
                </button>
              );
            })}
          </div>
          <p className="text-[11px] text-muted-foreground">Recommended plugins are marked in each category. Use the checkboxes to choose what to run.</p>
          <div className="mt-auto flex flex-wrap items-center gap-2 border-t pt-3">
            <Button type="button" variant="outline" size="xs" onClick={() => openView("all")} disabled={Boolean(error) || plugins.length === 0}>
              <Layers className="size-3.5" aria-hidden="true" />All plugins
            </Button>
            {selectedPluginIds.length > 0 && <Button type="button" variant="secondary" size="xs" onClick={() => openView("selected")}>Review selected ({selectedPluginIds.length})</Button>}
          </div>
        </div>
      ) : <>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" variant="ghost" size="xs" onClick={backToRecommendations}><ChevronLeft className="size-3.5" aria-hidden="true" />Back to recommendations</Button>
          <span className="text-xs font-medium">{recommendation ? `${recommendation.label} plugins` : view === "selected" ? "Selected plugins" : "All plugins"}</span>
          <div className="ml-auto flex flex-wrap gap-2">
            {recommendedIds.length > 0 && <Button type="button" variant="outline" size="xs" onClick={() => setSelectedPluginIds((ids) => Array.from(new Set([...ids, ...recommendedIds])))}>Select recommended</Button>}
            {view !== "selected" && selectedPluginIds.length > 0 && <Button type="button" variant="secondary" size="xs" onClick={() => openView("selected")}>Review selected ({selectedPluginIds.length})</Button>}
          </div>
        </div>
        <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_minmax(18rem,0.8fr)] gap-2">
          <div className="flex min-h-0 min-w-0 flex-col gap-2">
            <div className="rounded-sm border">
              <div className="flex h-8 items-center justify-between border-b px-2">
                <div className="text-xs font-medium uppercase text-muted-foreground">
                  Plugins
                </div>
                <Badge variant="secondary" className="h-5 rounded-sm text-[11px]">
                  {selectedPluginIds.length} selected
                </Badge>
              </div>
              <div className="grid grid-cols-[minmax(0,1fr)_auto_auto] gap-1 p-2">
                <Input
                  className="h-8 rounded-sm text-xs"
                  value={pluginFilter}
                  aria-label="Filter plugins"
                  placeholder="Filter by name, type, or id"
                  onChange={(event) => setPluginFilter(event.target.value)}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  className="h-7 rounded-sm px-2 text-xs"
                  disabled={visiblePlugins.length === 0}
                  onClick={() =>
                    setSelectedPluginIds((ids) => Array.from(new Set([
                      ...ids, ...visiblePlugins.map((plugin) => plugin.id),
                    ])))
                  }
                >
                  Select All
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  className="h-7 rounded-sm px-2 text-xs"
                  disabled={selectedPluginIds.length === 0}
                  onClick={() => setSelectedPluginIds([])}
                >
                  Unselect All
                </Button>
                {(view === "all" || view === "other") && <div className="col-span-3 flex flex-wrap gap-1">
                  {pluginTargetFilters.filter((target) => target.target === "all" || categoryPlugins.some((plugin) => plugin.target === target.target)).map((targetFilter) => {
                    const isSelected =
                      pluginTargetFilter === targetFilter.target;

                    return (
                      <Button
                        key={targetFilter.target}
                        type="button"
                        variant={isSelected ? "secondary" : "outline"}
                        size="xs"
                        className="h-7 rounded-sm px-2 text-[11px]"
                        onClick={() => setPluginTargetFilter(targetFilter.target)}
                      >
                        {targetFilter.label}
                      </Button>
                    );
                  })}
                </div>}
              </div>
            </div>
            <div className="min-h-0 flex-1 overflow-auto rounded-sm border">
              {error ? <div role="alert" className="p-3 text-xs text-destructive">{error}</div> : visiblePlugins.length > 0 ? (
                <div className="divide-y">
                  {visiblePlugins.map((plugin) => {
                    const isSelected = selectedPluginIds.includes(
                      plugin.id,
                    );
                    const isActive = activePlugin?.id === plugin.id;
                    const history = runHistory[plugin.id];

                    return (
                      <div
                        key={plugin.id}
                        className={cn(
                          "grid cursor-pointer grid-cols-[1rem_minmax(0,1fr)] items-start gap-2 px-2 py-2 text-xs hover:bg-accent",
                          isActive && "bg-accent",
                        )}
                      >
                        <Checkbox
                          aria-label={`Select ${plugin.name}`}
                          checked={isSelected}
                          onCheckedChange={(checked) => {
                            togglePlugin(plugin, checked === true);
                          }}
                        />
                        <button
                          type="button"
                          aria-label={`View ${plugin.name} options`}
                          aria-pressed={isActive}
                          className="min-w-0 space-y-1 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
                          onClick={() => setActivePluginId(plugin.id)}
                        >
                          <span className="flex min-w-0 flex-wrap items-center gap-2">
                            <span className="truncate text-xs font-medium leading-none">{plugin.name}</span>
                            {recommendedIds.includes(plugin.id) && <Badge variant="outline" className="h-4 shrink-0 rounded-sm border-primary/30 bg-primary/10 px-1 text-[10px] text-primary">Recommended</Badge>}
                            {history?.previousAttempts > 0 && <Badge variant="outline" className="h-4 shrink-0 rounded-sm px-1 text-[10px]"
                              title={`${history.completedRuns} completed run(s) in ${history.previousAttempts} previous attempt(s) for this datasource. Select the checkbox to run again.`}>
                              {history.completedRuns > 0 ? "Previously run" : "Previously attempted"}
                            </Badge>}
                          </span>
                          <span className="grid min-w-0 grid-cols-[auto_minmax(0,1fr)] items-center gap-1 text-[11px] leading-tight">
                            <Badge
                              variant="secondary"
                              className="h-4 shrink-0 rounded-sm px-1 text-[10px]"
                            >
                              {plugin.type}
                            </Badge>
                            <span className="block truncate text-muted-foreground">
                              {plugin.description}
                            </span>
                          </span>
                        </button>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <div className="grid h-full place-items-center px-3 text-center text-xs text-muted-foreground">
                  {isPluginsLoading ? "Loading plugins" : "No plugins found."}
                </div>
              )}
            </div>
          </div>

          <div className="flex min-h-0 min-w-0 flex-col rounded-sm border">
            <div className="flex h-8 items-center border-b px-2">
              <div className="text-xs font-medium uppercase text-muted-foreground">
                Options
              </div>
            </div>
            {activePlugin ? (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto p-2 text-xs">
                <div className="min-w-0">
                  <div className="truncate font-medium">
                    {activePlugin.name}
                  </div>
                  <div className="mt-1 flex items-center gap-1">
                    <Badge
                      variant="secondary"
                      className="h-4 rounded-sm px-1 text-[10px]"
                    >
                      {getPluginTargetLabel(activePlugin.target)}
                    </Badge>
                    <span className="truncate text-[11px] text-muted-foreground">
                      {activePlugin.id}
                    </span>
                  </div>
                </div>
                <p className="text-[11px] text-muted-foreground">
                  {activePlugin.description}
                </p>
                {activeHistory && activeHistory.previousAttempts > 0 && <p className="rounded-sm border bg-muted/30 p-2 text-[11px] text-muted-foreground">
                  {activeHistory.completedRuns > 0
                    ? `Previously completed ${activeHistory.completedRuns} ${activeHistory.completedRuns === 1 ? "run" : "runs"} for this datasource.`
                    : "Previously attempted for this datasource, with no completed run."} Select the checkbox to run it again.
                </p>}
                <label className="flex items-center gap-2 rounded-sm border px-2 py-1.5">
                  <Checkbox
                    checked={selectedPluginIds.includes(activePlugin.id)}
                    onCheckedChange={(checked) => {
                      togglePlugin(activePlugin, checked === true);
                    }}
                  />
                  <span>{activeHistory?.previousAttempts ? "Rerun plugin" : "Run plugin"}</span>
                </label>
                <Separator />
                <div className="grid grid-cols-[5rem_1fr] gap-x-2 gap-y-1">
                  <div className="text-muted-foreground">Datasource</div>
                  <div className="truncate">{datasourceName}</div>
                  <div className="text-muted-foreground">Sources</div>
                  <div>{sourceCount}</div>
                  <div className="text-muted-foreground">Mode</div>
                  <div>{activePlugin.mode}</div>
                  <div className="text-muted-foreground">Type</div>
                  <div className="truncate">{activePlugin.type}</div>
                  <div className="text-muted-foreground">Target</div>
                  <div>{getPluginTargetLabel(activePlugin.target)}</div>
                </div>
                {(activePlugin.options ?? []).length > 0 ? (
                  <div className="mt-auto grid gap-2 rounded-sm border p-2">
                    {activePlugin.options?.map((option) => (
                      <label key={option.id} className="grid gap-1">
                        {option.type === "checkbox" ? (
                          <span className="flex items-center gap-2">
                            <Checkbox
                              aria-label={option.label}
                              checked={(pluginOptionValues[activePlugin.id]?.[option.id] ?? option.defaultValue) === "true"}
                              onCheckedChange={(checked) => {
                                setPluginOptionValues((current) => ({
                                  ...current,
                                  [activePlugin.id]: {
                                    ...current[activePlugin.id],
                                    [option.id]: String(checked === true),
                                  },
                                }));
                              }}
                            />
                            <span className="font-medium">{option.label}</span>
                          </span>
                        ) : option.type === "text" ? <>
                          <span className="font-medium">{option.label}</span>
                          <Input
                            className="h-7 rounded-sm text-xs"
                            value={pluginOptionValues[activePlugin.id]?.[option.id] ?? option.defaultValue}
                            onChange={(event) => {
                              const value = event.target.value;
                              setPluginOptionValues((current) => ({
                                ...current,
                                [activePlugin.id]: { ...current[activePlugin.id], [option.id]: value },
                              }));
                            }}
                          />
                        </> : <>
                        <span className="font-medium">{option.label}</span>
                        <select
                          className="h-7 rounded-sm border bg-background px-2 text-xs"
                          value={
                            pluginOptionValues[activePlugin.id]?.[
                              option.id
                            ] ?? option.defaultValue
                          }
                          onChange={(event) => {
                            const value = event.target.value;
                            setPluginOptionValues((current) => ({
                              ...current,
                              [activePlugin.id]: {
                                ...current[activePlugin.id],
                                [option.id]: value,
                              },
                            }));
                          }}
                        >
                          {option.choices.map((choice) => (
                            <option key={choice.value} value={choice.value}>
                              {choice.label}
                            </option>
                          ))}
                        </select>
                        </>}
                        {option.description && (
                          <span className="text-[10px] text-muted-foreground">
                            {option.description}
                          </span>
                        )}
                      </label>
                    ))}
                  </div>
                ) : (
                  <div className="mt-auto rounded-sm border border-dashed px-2 py-2 text-[11px] text-muted-foreground">
                    This plugin does not expose configurable options yet.
                  </div>
                )}
              </div>
            ) : (
              <div className="grid flex-1 place-items-center px-3 text-center text-xs text-muted-foreground">
                Select a plugin to view options.
              </div>
            )}
          </div>
        </div>
      </>}
    </fieldset>
  );
}
