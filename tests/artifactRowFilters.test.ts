import { expect, test } from "bun:test";
import { filterArtifactRows, type ArtifactColumnFilter, type ArtifactRowQuery } from "../src/features/artifacts/utils/artifactRowFilters";
import type { CustomTableView } from "../src/features/artifacts/utils/customTableGrouping";

const table: CustomTableView = {
  name: "Messages", columns: ["id", "sender", "message", "flag", "note"].map(key => ({ key, label: key })),
  deduplication: { mode: "group" }, sources: [{ artifactId: "one", filePath: "/messages.db" }], totalOccurrences: 5,
  rows: [
    { values: { id: 0, sender: "Zoë", message: "Code 100%_", flag: false, note: null }, occurrenceCount: 2, primarySourceIndex: 0 },
    { values: { id: 1, sender: "ZOË", message: "Code 100X", flag: true, note: "" }, occurrenceCount: 1, primarySourceIndex: 0 },
    { values: { id: 2, sender: "Bob", message: "Other", flag: 0, note: " " }, occurrenceCount: 1, primarySourceIndex: 0 },
    { values: { id: 3, sender: "Alice", message: "Hello", flag: 1, note: "value" }, occurrenceCount: 1, primarySourceIndex: 0 },
  ],
};
const query = (query = "", columnFilters: ArtifactColumnFilter[] = []): ArtifactRowQuery => ({ query, columnFilters });
const filter = (key: string, value: string, operator: ArtifactColumnFilter["operator"] = "contains"): ArtifactColumnFilter => ({ key, operator, value });
const ids = (request: ArtifactRowQuery) => filterArtifactRows(table, request)?.rows.map(row => row.values.id);

test("artifact search matches values across all rows and combines column filters with AND", () => {
  const result = filterArtifactRows(table, query("zoë", [filter("message", "%_"), filter("id", "0", "equals"), filter("flag", "false", "equals")]));
  expect(result?.rows).toEqual([table.rows[0]]);
  expect(result?.rows[0]).toBe(table.rows[0]);
  expect(result?.sources).toBe(table.sources);
  expect(result?.totalOccurrences).toBe(2);
  expect(ids(query("zoë"))).toEqual([0, 1]);
  expect(ids(query("sender"))).toEqual([]);
  expect(table.rows.length).toBe(4);
  expect(filterArtifactRows(table, query())).toBe(table);
});

test("column operators distinguish blanks, zero and false, and use literal substring matches", () => {
  expect(ids(query("", [filter("message", "%_")]))).toEqual([0]);
  expect(ids(query("", [filter("sender", "ZOË", "equals")]))).toEqual([0, 1]);
  expect(ids(query("", [filter("sender", "zoë", "notEquals")]))).toEqual([2, 3]);
  expect(ids(query("", [filter("sender", "oë", "notContains")]))).toEqual([2, 3]);
  expect(ids(query("", [filter("sender", "z", "startsWith")]))).toEqual([0, 1]);
  expect(ids(query("", [filter("message", "100X", "endsWith")]))).toEqual([1]);
  expect(ids(query("", [filter("note", "", "isEmpty")]))).toEqual([0, 1, 2]);
  expect(ids(query("", [filter("note", "", "isNotEmpty")]))).toEqual([3]);
  expect(ids(query("", [filter("flag", "0", "equals")]))).toEqual([2]);
  expect(ids(query("", [filter("unknown", "x")]))).toEqual([]);
});
