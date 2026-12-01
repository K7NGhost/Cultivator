import { createPortableMapHtml } from "@/features/mapping/export/exportMapHtml";
import { listSavedPoints, type PointSnapshot } from "@/features/mapping/services/savedPoints";
import type { ReportRequest, InteractiveReportMap } from "../types";

/** Use the original self-contained MapLibre export, once per point section. */
export async function prepareInteractiveMaps(database: string, request: ReportRequest): Promise<InteractiveReportMap[]> {
  if (!request.includeMap) return [];
  const maps: InteractiveReportMap[] = [];
  for (const [section, kind] of [["mapPoints", "map"], ["dronePoints", "drone"]] as const) {
    if (!request.sections.includes(section)) continue;
    const selections = (await listSavedPoints(database, kind)).filter(item => !request.mapSelectionIds?.length || request.mapSelectionIds.includes(item.id));
    if (!selections.length) continue;
    const snapshots = selections.map(selection => JSON.parse(selection.payload) as PointSnapshot);
    const layers = snapshots.flatMap((snapshot, index) => snapshot.layers.filter(layer => layer.collection.features.length > 0)
      .map(layer => ({ ...layer, id: `${selections[index].id}:${layer.id}`, label: `${selections[index].name} / ${layer.label}` })));
    if (!layers.length) continue;
    const selectionDigests = await Promise.all(selections.map(async selection => ({ id: selection.id,
      sha256: Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(selection.payload))), byte => byte.toString(16).padStart(2, "0")).join(""),
    })));
    const savedBasemap = request.mapBasemap?.startsWith("saved-") ? await (await import("./offlineBasemap")).captureOfflineBasemap(layers, request.mapBasemap === "saved-satellite" ? "satellite" : "streets") : undefined;
    maps.push({ section, selectionDigests, html: createPortableMapHtml({
      title: `${request.title} — ${kind === "map" ? "Saved map points" : "Saved drone points"}`, layers,
      dates: snapshots.length === 1 ? snapshots[0].dates : { from: "", to: "", includeUndated: true }, timeZone: snapshots[0].timeZone,
      scopeDescription: snapshots.map((snapshot,index) => `${selections[index].name}: ${snapshot.dates.from || "any start"} through ${snapshot.dates.to || "any end"}; daily time ${snapshot.dates.fromTime || "00:00:00"} through ${snapshot.dates.toTime || "23:59:59"}; timezone ${snapshot.timeZone}. Missing dates/times ${snapshot.dates.includeUndated ? "included" : "excluded"}.`).join("\n"),
      savedBasemap,
      basemap: savedBasemap ? "saved" : request.mapBasemap === "streets" ? "streets" : request.mapBasemap === "offline" ? "offline" : "satellite",
    }) });
  }
  return maps;
}
