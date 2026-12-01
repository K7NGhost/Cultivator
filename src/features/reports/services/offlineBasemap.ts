import { Map as LibreMap, setWorkerUrl, type ErrorEvent as MapErrorEvent } from "maplibre-gl";
import workerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import "maplibre-gl/dist/maplibre-gl.css";
import { basemapStyle, type Basemap } from "@/lib/maps/mapStyles";
import { installBasemapImageResolver } from "@/lib/maps/mapImages";
import { geometryBounds } from "@/features/mapping/lib/mapFeatures";
import type { VisibleMapLayer } from "@/features/mapping/types";
import type { SavedBasemap } from "@/features/mapping/export/createMapHtml";

/** Save a fitted basemap viewport; MapLibre still renders and navigates the evidence points separately. */
export async function captureOfflineBasemap(layers: VisibleMapLayer[], kind: Basemap): Promise<SavedBasemap> {
  const bounds = geometryBounds(layers.flatMap(layer => layer.collection.features.map(feature => feature.geometry)));
  if (!bounds || bounds[0][1] < -85.0511 || bounds[1][1] > 85.0511) throw new Error("This area cannot be captured in the basemap projection. Use points only or narrow the saved area.");
  const host = document.createElement("div");
  Object.assign(host.style, { position: "fixed", left: "-12000px", top: "0", width: "1024px", height: "640px", pointerEvents: "none" });
  document.body.append(host);
  let map: LibreMap | undefined;
  try {
    setWorkerUrl(workerUrl);
    map = new LibreMap({ container: host, style: basemapStyle(kind), bounds, fitBoundsOptions: { padding: 80, maxZoom: 16 },
      interactive: false, attributionControl: false, canvasContextAttributes: { preserveDrawingBuffer: true }, pixelRatio: 1, fadeDuration: 0 });
    installBasemapImageResolver(map);
    const current = map;
    await new Promise<void>((resolve, reject) => {
      const clean = () => { clearTimeout(timer); current.off("error", failed); current.off("idle", ready); };
      const failed = (event: MapErrorEvent) => { clean(); reject(new Error(`Could not save the ${kind} basemap: ${event.error.message}. Connect to the internet and try again.`)); };
      const ready = () => { if (current.isStyleLoaded() && current.areTilesLoaded()) { clean(); resolve(); } };
      const timer = window.setTimeout(() => { clean(); reject(new Error("Basemap capture timed out. Connect to the internet and try again.")); }, 45_000);
      current.on("error", failed); current.on("idle", ready);
    });
    const area = current.getBounds();
    const west = area.getWest(), east = area.getEast(), south = area.getSouth(), north = area.getNorth();
    if (east - west >= 360) throw new Error("The saved area is too wide for an offline basemap image. Save a smaller area or use an online basemap.");
    const blob = await new Promise<Blob>((resolve, reject) => current.getCanvas().toBlob(value => value ? resolve(value) : reject(new Error("Could not capture the basemap image.")), "image/png"));
    if (blob.size > 4 * 1024 * 1024) throw new Error("Basemap capture exceeds 4 MiB. Save a smaller area.");
    const image = await new Promise<string>((resolve, reject) => { const reader = new FileReader(); reader.onload = () => resolve(String(reader.result)); reader.onerror = () => reject(new Error("Could not read the basemap image.")); reader.readAsDataURL(blob); });
    return { image, coordinates: [[west,north],[east,north],[east,south],[west,south]], capturedAt: new Date().toISOString(), kind,
      attribution: kind === "satellite" ? 'Imagery © Esri, Maxar, Earthstar Geographics, and the GIS User Community' : '© OpenFreeMap © OpenMapTiles · Data © OpenStreetMap contributors' };
  } finally { map?.remove(); host.remove(); }
}
