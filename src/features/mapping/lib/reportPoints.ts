import type { Geometry, Position } from "geojson";
import { sourceFeatureIndex } from "./mapFeatures";
import type { VisibleMapLayer } from "../types";

function positions(geometry: Geometry): Position[] {
  if (geometry.type === "GeometryCollection") return geometry.geometries.flatMap(positions);
  const collect = (value: unknown): Position[] => {
    if (!Array.isArray(value)) return [];
    if (typeof value[0] === "number" && typeof value[1] === "number") return [value as Position];
    return value.flatMap(collect);
  };
  return collect(geometry.coordinates);
}

/** Expand tracks before date filtering, retaining original feature/vertex references. */
export function reportPointLayers(layers: VisibleMapLayer[]): VisibleMapLayer[] {
  return layers.map(layer => {
    const features = layer.collection.features.flatMap((feature, index) => {
      if (feature.properties?.cultivatorPointKey) return [feature];
      const points = positions(feature.geometry);
      const properties = feature.properties ?? {};
      const times = properties.coordinateTimes ?? properties.times;
      const flattened: unknown[] = Array.isArray(times) ? times.flat(Infinity) : [];
      const common = { ...properties };
      if (flattened.length === points.length) {
        for (const key of Object.keys(common)) if (["time","timestamp","datetime","date","recordedat","visitedat","begin","start","starttime","startdate","end","stop","endtime","enddate","coordinatetimes","times"].includes(key.toLowerCase().replace(/[ _-]/g,""))) delete common[key];
      }
      return points.map((coordinates, vertex) => ({
        type: "Feature" as const, geometry: { type: "Point" as const, coordinates },
        properties: { ...common, ...(flattened.length === points.length ? { timestamp: flattened[vertex], coordinateTimes: undefined, times: undefined } : {}),
          sourceFeature: sourceFeatureIndex(layer, index), sourceVertex: vertex,
          cultivatorPointKey: `${layer.id}:${sourceFeatureIndex(layer, index)}:${vertex}` },
      }));
    });
    return { ...layer, featureCount: features.length, featureIndices: undefined, collection: { type: "FeatureCollection", features } };
  });
}
