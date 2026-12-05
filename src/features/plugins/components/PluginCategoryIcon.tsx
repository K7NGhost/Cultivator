import { Drone, MapPinned, Wrench } from "lucide-react";
import type { PluginRecommendationCategory } from "../utils/pluginRecommendations";

export function PluginCategoryIcon({ category, className }: { category: PluginRecommendationCategory; className?: string }) {
  if (category === "ios") {
    return <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true" focusable="false">
      <path d="M17.05 20.28c-.98.95-2.05.8-3.08.35-1.09-.46-2.09-.48-3.24 0-1.44.62-2.2.44-3.06-.35C2.79 15.25 3.39 7.59 8.93 7.31c1.35.07 2.29.75 3.08.81 1.18-.24 2.31-.94 3.57-.85 1.51.12 2.65.72 3.4 1.8-3.12 1.87-2.38 5.98.48 7.13-.57 1.5-1.31 2.99-2.42 4.08ZM11.91 7.25c-.15-2.23 1.66-4.07 3.74-4.25.29 2.58-2.34 4.5-3.74 4.25Z" />
    </svg>;
  }
  if (category === "android") {
    return <svg viewBox="0 0 24 24" className={className} fill="currentColor" aria-hidden="true" focusable="false">
      <path d="m7.3 2.3 1.1 1.9a7.5 7.5 0 0 1 7.2 0l1.1-1.9.9.5-1.1 1.9A6.4 6.4 0 0 1 19 9H5a6.4 6.4 0 0 1 2.5-4.3L6.4 2.8ZM5 10h14v8a1 1 0 0 1-1 1h-1v2a1 1 0 0 1-2 0v-2H9v2a1 1 0 0 1-2 0v-2H6a1 1 0 0 1-1-1Z" />
      <rect x="1.5" y="9.5" width="2.5" height="8" rx="1.25" /><rect x="20" y="9.5" width="2.5" height="8" rx="1.25" />
      <circle cx="8.5" cy="6.5" r=".7" className="fill-card" /><circle cx="15.5" cy="6.5" r=".7" className="fill-card" />
    </svg>;
  }
  const Icon = category === "map" ? MapPinned : category === "drone" ? Drone : Wrench;
  return <Icon className={className} aria-hidden="true" />;
}
