import { expect, test } from "bun:test";
import { reportPointLayers } from "../src/features/mapping/lib/reportPoints";
import { filterMapDates } from "../src/features/mapping/lib/dateFilter";
import type { VisibleMapLayer } from "../src/features/mapping/types";

test("track points use their own timestamps and preserve source vertex references", () => {
  const layer: VisibleMapLayer = { id:"track", label:"Track", filePath:"/source.gpx", datasourceId:"source", format:"gpx", color:"#f97316", warnings:[], featureCount:1,positionCount:3,
    collection:{type:"FeatureCollection",features:[{type:"Feature", geometry:{type:"LineString",coordinates:[[10,20],[11,21],[12,22]]},properties:{time:"2026-01-01T00:00:00Z",coordinateTimes:["2026-01-01T00:00:00Z","2026-01-02T00:00:00Z",null]}}]} };
  const points=reportPointLayers([layer]);
  const filtered=filterMapDates(points,{from:"2026-01-02",to:"2026-01-02",includeUndated:false},"UTC");
  expect(filtered.matched).toBe(1);
  expect(filtered.layers[0].collection.features[0].geometry).toEqual({type:"Point",coordinates:[11,21]});
  expect(filtered.layers[0].collection.features[0].properties?.cultivatorPointKey).toBe("track:0:1");
  expect(reportPointLayers(filtered.layers)[0].collection.features).toEqual(filtered.layers[0].collection.features);
  expect(layer.collection.features[0].geometry.type).toBe("LineString");
});
