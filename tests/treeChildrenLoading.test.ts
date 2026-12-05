import { expect, test } from "bun:test";
import { TreeChildrenLoader } from "../src/features/files/services/treeChildrenLoader";
import { needsTreeChildren, openUnloadedTreeNodes } from "../src/features/files/services/treeLoading";
import type { EvidenceTreeNode } from "../src/features/evidence/model/types";

const folder = (id: string, children?: EvidenceTreeNode[]): EvidenceTreeNode => ({
  id, name: id, path: `/${id}`, kind: "directory", childCount: 10, files: 10, children,
});

test("restored open folders load recursively as children arrive, but closed ancestors do not", () => {
  const child = folder("child");
  let nodes = [folder("root")];
  const open = new Set(["root", "child"]);
  expect(openUnloadedTreeNodes(nodes, id => open.has(id), {}).map(node => node.id)).toEqual(["root"]);
  nodes = [folder("root", [child, folder("closed")])];
  expect(openUnloadedTreeNodes(nodes, id => open.has(id), {}).map(node => node.id)).toEqual(["child"]);
  open.delete("root");
  expect(openUnloadedTreeNodes(nodes, id => open.has(id), {})).toEqual([]);
});

test("pending and failed folders do not repeatedly reload; empty and unknown directories stay distinct", () => {
  const nodes = [folder("pending"), folder("failed"), folder("ready", [])];
  expect(openUnloadedTreeNodes(nodes, () => true, { pending: { status: "loading" }, failed: { status: "error", message: "Unavailable" } })).toEqual([]);
  expect(needsTreeChildren({ ...folder("empty"), files: 0, childCount: 0 })).toBe(false);
  expect(needsTreeChildren({ ...folder("unknown"), files: 0, childCount: undefined })).toBe(true);
  expect(needsTreeChildren({ ...folder("zip"), name: "source.zip", kind: "file", files: 0, childCount: 0 })).toBe(true);
  expect(needsTreeChildren({ ...folder("more"), loadMore: { parentId: "zip", offset: 1000 } })).toBe(false);
});

test("expanding many branches bounds work and duplicate expands share a request", async () => {
  const loader = new TreeChildrenLoader<number>(2);
  const finish: Array<() => void> = [];
  let started = 0;
  const promises = Array.from({ length: 8 }, (_, index) => loader.load(String(index), () => {
    started++;
    return new Promise(resolve => finish.push(() => resolve(index)));
  }));
  expect(loader.load("0", async () => 99)).toBe(promises[0]);
  await Bun.sleep(1);
  expect(started).toBe(2);
  for (let i = 0; i < 4; i++) { finish.splice(0).forEach(resolve => resolve()); await Bun.sleep(1); }
  expect(await Promise.all(promises)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
  loader.clear();
});

test("a stuck IPC request times out, frees its slot, and a retry ignores its late result", async () => {
  const loader = new TreeChildrenLoader<string>(1, 10);
  let late!: (value: string) => void;
  const failed = loader.load("stuck", () => new Promise(resolve => { late = resolve; })).catch(error => error);
  const following = loader.load("next", async () => "next children");
  expect((await failed).message).toContain("timed out");
  expect(await following).toBe("next children");
  expect(loader.has("stuck")).toBe(false);
  const retry = loader.load("stuck", async () => "fresh children");
  late("obsolete children");
  expect(await retry).toBe("fresh children");
  expect(loader.has("stuck")).toBe(false);
});

test("switching cases cancels active and queued consumers without invoking queued work", async () => {
  const loader = new TreeChildrenLoader<string>(1);
  let late!: (value: string) => void;
  let queuedStarted = false;
  const old = loader.load("same-path", () => new Promise(resolve => { late = resolve; })).catch(error => error);
  const queued = loader.load("queued", async () => { queuedStarted = true; return "old"; }).catch(error => error);
  await Bun.sleep(1);
  loader.clear();
  expect((await old).name).toBe("AbortError");
  expect((await queued).name).toBe("AbortError");
  const fresh = loader.load("same-path", async () => "new case");
  late("old case");
  expect(await fresh).toBe("new case");
  expect(queuedStarted).toBe(false);
});
