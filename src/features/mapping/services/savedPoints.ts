import { getCaseDatabase } from "@/features/cases";
import type { VisibleMapLayer } from "../types";
import type { MapDateFilter } from "../lib/dateFilter";

export type PointKind = "map" | "drone";
export type SavedPointSelection = { id: string; name: string; kind: PointKind; createdAt: string; payload: string };
export type PointSnapshot = { layers: VisibleMapLayer[]; dates: MapDateFilter; timeZone: string };

async function database(path: string) {
  const db = await getCaseDatabase(path);
  await db.execute(`CREATE TABLE IF NOT EXISTS map_point_selections (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('map','drone')),
    created_at TEXT NOT NULL, payload TEXT NOT NULL)`);
  return db;
}
export async function listSavedPoints(path: string, kind: PointKind) {
  return (await database(path)).select<SavedPointSelection[]>(
    "SELECT id,name,kind,created_at AS createdAt,payload FROM map_point_selections WHERE kind=$1 ORDER BY created_at DESC,id", [kind]);
}
export async function savePoints(path: string, kind: PointKind, name: string, snapshot: PointSnapshot) {
  const count = snapshot.layers.reduce((sum, layer) => sum + layer.collection.features.length, 0);
  if (!name.trim() || name.length > 200 || !count) throw new Error("Enter a selection name and choose points to save.");
  if (count > 100_000) throw new Error("Save at most 100,000 points at a time. Narrow the date range or visible layers.");
  await (await database(path)).execute("INSERT INTO map_point_selections(id,name,kind,created_at,payload) VALUES($1,$2,$3,$4,$5)",
    [crypto.randomUUID(), name.trim(), kind, new Date().toISOString(), JSON.stringify({ ...snapshot, layers: snapshot.layers.filter(layer => layer.collection.features.length > 0) })]);
}
export async function deleteSavedPoints(path: string, id: string) {
  await (await database(path)).execute("DELETE FROM map_point_selections WHERE id=$1", [id]);
}
