import { invoke } from "@tauri-apps/api/core";
import { createMapHtml, type MapHtmlOptions } from "./createMapHtml";
import library from "maplibre-gl/dist/maplibre-gl.mjs?raw";
import worker from "virtual:map-export-worker";
import mapCss from "maplibre-gl/dist/maplibre-gl.css?raw";
import license from "./maplibre-license.txt?raw";
import runtime from "./mapHtmlRuntime.js?raw";
import css from "./mapHtml.css?raw";

export function createPortableMapHtml(options: MapHtmlOptions) { return createMapHtml({ ...options, streetStyleUrl: options.streetStyleUrl ?? import.meta.env.VITE_MAP_STYLE_URL }, { library, worker, mapCss, license, runtime, css }); }

export async function exportMapHtml(caseDatabasePath: string, options: MapHtmlOptions) {
  const html = createPortableMapHtml(options);
  return invoke<string | null>("export_map_html", { caseDatabasePath, html });
}
