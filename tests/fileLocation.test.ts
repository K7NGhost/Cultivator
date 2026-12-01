import { expect, test } from "bun:test";
import type { EvidenceDirectoryEntry, EvidenceTreeNode } from "../src/features/evidence/model/types";
import { containsFilePath, mediaFileLocationUrl, resolveFileLocation } from "../src/features/files/services/fileLocation";

const entry = (path: string, kind: "file" | "directory" = "directory"): EvidenceDirectoryEntry =>
  ({ id: path, name: path.split("/").at(-1)!, path, kind });
const root = (path: string): EvidenceTreeNode => ({ ...entry(path), id: "root", files: 0 });

test("file locations respect path boundaries, Windows spelling and POSIX case", () => {
  expect(containsFilePath("C:\\Evidence\\Photos", "c:/evidence/photos/image.jpg")).toBe(true);
  expect(containsFilePath("C:/Evidence/Photos", "C:/Evidence/Photos-old/image.jpg")).toBe(false);
  expect(containsFilePath("/case/Photos", "/case/photos/image.jpg")).toBe(false);
  expect(containsFilePath("C:/", "c:/image.jpg")).toBe(true);
});

test("revealing a file loads its ancestors and returns the file with its siblings", async () => {
  const photo = entry("C:/evidence/DCIM/Camera/a & b.jpg", "file");
  const directories: Record<string, EvidenceDirectoryEntry[]> = {
    "C:/evidence": [entry("C:/evidence/DCIM")],
    "C:/evidence/DCIM": [entry("C:/evidence/DCIM/Camera")],
    "C:/evidence/DCIM/Camera": [entry("C:/evidence/DCIM/Camera/other.jpg", "file"), photo],
  };
  const result = await resolveFileLocation([root("C:/evidence")], photo.path,
    async node => ({ entries: directories[node.path] }), () => {});
  expect(result.directory.path).toBe("C:/evidence/DCIM/Camera");
  expect(result.entry).toEqual(photo);
  expect(result.entries).toHaveLength(2);
  expect(result.branches).toHaveLength(3);
  expect(result.branches[1].parent.id).toBe(result.branches[0].children[0].id);
});

test("a file beyond the native listing limit is resolved directly", async () => {
  const photo = entry("C:/evidence/last.jpg", "file");
  const described: string[] = [];
  const result = await resolveFileLocation([root("C:/evidence")], photo.path,
    async () => ({ entries: [entry("C:/evidence/first.jpg", "file")] }), () => {},
    async path => { described.push(path); return photo; });
  expect(described).toEqual([photo.path]);
  expect(result.entry).toEqual(photo);
  expect(result.entries).toContain(photo);
  expect(result.branches[0].children.some(child => child.path === photo.path)).toBe(true);
});

test("staged ZIP images navigate using original archive provenance", () => {
  const archive = "C:\\evidence\\Android & Phone.zip";
  const member = "data/media/0/DCIM/Camera/a #1 & 2.jpg";
  const url = mediaFileLocationUrl({ path: "C:/case/artifacts/image-metadata/zip/random/a.jpg",
    metadata: [{ label: "Archive path", value: archive }, { label: "Archive member", value: member }] });
  const params = new URLSearchParams(url.split("?")[1]);
  expect(params.get("path")).toBe(archive);
  expect(params.get("member")).toBe(member);
});

test("ZIP images resolve through later archive pages using opaque entry IDs and case-sensitive member names", async () => {
  const zip = "C:/evidence/phone.zip";
  const virtualRoot = `zip://${Buffer.from(zip).toString("hex")}/revision`;
  const zipEntry = (id: number, name: string, member: string, kind: "directory" | "file" = "directory") =>
    ({ ...entry(`${virtualRoot}/${id}/${name}`, kind), displayPath: `${zip}!/${member}` });
  const dcim = zipEntry(42, "DCIM", "DCIM");
  const photo = zipEntry(99, "photo.jpg", "DCIM/photo.jpg", "file");
  const calls: Array<[string, number]> = [];
  const result = await resolveFileLocation([{ ...root(zip), kind: "file" }], zip,
    async (node, offset) => {
      calls.push([node.path, offset]);
      const entries = node.path === zip ? (offset === 0
        ? [zipEntry(12, "unrelated", "unrelated")] : [dcim]) : [zipEntry(98, "PHOTO.jpg", "DCIM/PHOTO.jpg", "file"), photo];
      return { entries, archive: { entries, offset, limit: 1, totalCount: 2, hasNextPage: node.path === zip && offset === 0 } };
    }, () => {}, undefined, "DCIM/photo.jpg");
  expect(calls).toEqual([[zip, 0], [zip, 1], [dcim.path, 0]]);
  expect(result.entry.path).toBe(photo.path);
  expect(result.directory.path).toBe(dcim.path);
  expect(result.archive?.offset).toBe(0);
});

test("direct ZIP image URIs use their recorded member path to find ancestor directories", async () => {
  const zip = "C:/evidence/phone.zip";
  const prefix = `zip://${Buffer.from(zip).toString("hex")}/revision`;
  const dcim = { ...entry(`${prefix}/71/DCIM`), displayPath: `${zip}!/DCIM` };
  const photo = { ...entry(`${prefix}/83/photo.jpg`, "file"), displayPath: `${zip}!/DCIM/photo.jpg` };
  const result = await resolveFileLocation([{ ...root(zip), kind: "file" }], photo.path,
    async node => ({ entries: node.path === zip ? [dcim] : [photo] }), () => {},
    async path => { expect(path).toBe(photo.path); return photo; });
  expect(result.entry).toEqual(photo);
  expect(result.directory.path).toBe(dcim.path);
});

test("navigation cancellation stops traversal after a pending directory read", async () => {
  let cancelled = false;
  let reads = 0;
  await expect(resolveFileLocation([root("/evidence")], "/evidence/DCIM/photo.jpg",
    async () => { reads++; cancelled = true; return { entries: [entry("/evidence/DCIM")] }; },
    () => { if (cancelled) throw new Error("cancelled"); })).rejects.toThrow("cancelled");
  expect(reads).toBe(1);
});
