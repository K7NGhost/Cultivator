import type { PythonPlugin } from "../model/types";

export type PluginRecommendationCategory = "ios" | "android" | "map" | "drone" | "other";

export const pluginRecommendations = [
  { id: "ios", label: "iOS", description: "iOS Artifacts + Image Metadata", recommendedPluginIds: ["ios-artifacts", "image-metadata"] },
  { id: "android", label: "Android", description: "Android Artifacts + Image Metadata", recommendedPluginIds: ["android-artifacts", "image-metadata"] },
  { id: "map", label: "Map", description: "Map Files", recommendedPluginIds: ["map-files"] },
  { id: "drone", label: "Drone", description: "Drone Telemetry", recommendedPluginIds: ["drone-telemetry"] },
  { id: "other", label: "Other", description: "Archive Extractor & supporting tools", recommendedPluginIds: ["archive-extractor"] },
] as const;

export function getCategoryPlugins(plugins: PythonPlugin[], category: PluginRecommendationCategory): PythonPlugin[] {
  return plugins.filter((plugin) => {
    switch (category) {
      case "ios": return plugin.target === "ios" || plugin.id === "image-metadata";
      case "android": return plugin.target === "android" || plugin.id === "image-metadata";
      case "map": return plugin.id === "map-files";
      case "drone": return plugin.id === "drone-telemetry";
      case "other": return plugin.target !== "ios" && plugin.target !== "android"
        && plugin.id !== "map-files" && plugin.id !== "drone-telemetry";
    }
  });
}

export function getRecommendedPluginIds(plugins: PythonPlugin[], category: PluginRecommendationCategory): string[] {
  const installed = new Set(plugins.map((plugin) => plugin.id));
  return pluginRecommendations.find((profile) => profile.id === category)!.recommendedPluginIds.filter((id) => installed.has(id));
}
