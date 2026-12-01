import { Settings } from "lucide-react";
import { PluginModels } from "./PluginModels";
import { TimeZonePreferences } from "./TimeZonePreferences";
import { IndexingPreferences } from "./IndexingPreferences";
import { McpPreferences } from "./McpPreferences";
import { MediaAnalysisPreferences, MediaGalleryPreferences } from "./MediaPerformancePreferences";

export function SettingsPage() {
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-2 border-b px-2">
        <Settings className="size-3.5" /><h1 className="text-xs font-medium">Settings</h1>
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-2">
        <div className="mx-auto grid w-full max-w-3xl gap-2">
          <p className="pb-1 text-[11px] text-muted-foreground">Expand a section to view and change its settings.</p>
          <TimeZonePreferences />
          <IndexingPreferences />
          <McpPreferences />
          <MediaGalleryPreferences />
          <MediaAnalysisPreferences />
          <PluginModels />
        </div>
      </div>
    </div>
  );
}
