import type { EvidenceDirectoryEntry, EvidenceTreeNode } from "@/features/evidence";
import { archiveSourcePath, type ArchiveDirectoryPage } from "./archiveBrowser";
import type { MediaItem } from "@/features/media/model/types";

export function fileLocationUrl(path: string, member?: string) {
  const params = new URLSearchParams(member ? { path, member } : { path });
  return `/files?${params}`;
}

export function mediaFileLocationUrl(item: Pick<MediaItem, "path" | "metadata">) {
  const archive = item.metadata.find(field => field.label === "Archive path")?.value;
  const member = item.metadata.find(field => field.label === "Archive member")?.value;
  return archive && member ? fileLocationUrl(archive, member) : fileLocationUrl(item.path);
}

function cleaned(path: string) {
  return path.replace(/\\/g, "/").replace(/^\/\/\?\//, "").replace(/\/+$/, "");
}

function normalized(path: string) {
  const value = cleaned(path);
  return /^[a-z]:/i.test(value) || value.startsWith("//") ? value.toLowerCase() : value;
}

export function containsFilePath(directory: string, file: string): boolean {
  const parent = normalized(directory);
  const child = normalized(file);
  return child === parent || child.startsWith(`${parent}/`);
}

export function nestedFileNode(parent: EvidenceTreeNode, entry: EvidenceDirectoryEntry): EvidenceTreeNode {
  return { ...entry, id: `${parent.id}:${entry.path}`, files: entry.childCount ?? 0 };
}

type DirectoryPage = { entries: EvidenceDirectoryEntry[]; archive?: ArchiveDirectoryPage };

/** Resolve one branch, including lazy directories and paged ZIP members. */
export async function resolveFileLocation(
  roots: EvidenceTreeNode[],
  path: string,
  readDirectory: (node: EvidenceTreeNode, offset: number) => Promise<DirectoryPage>,
  check: () => void,
  describePath?: (path: string) => Promise<EvidenceDirectoryEntry | undefined>,
  archiveMember?: string | null,
) {
  const source = archiveSourcePath(path) ?? path;
  let member = archiveMember?.replace(/\\/g, "/");
  if (archiveSourcePath(path) && !member && describePath) {
    const entry = await describePath(path);
    check();
    const marker = `${source}!/`;
    member = entry?.displayPath?.startsWith(marker) ? entry.displayPath.slice(marker.length) : undefined;
  }
  const entryMember = (entry: Pick<EvidenceDirectoryEntry, "path" | "displayPath">) => {
    const archive = archiveSourcePath(entry.path);
    if (!archive || normalized(archive) !== normalized(source)) return undefined;
    // ZIP URIs contain entry IDs, not an ancestry path. displayPath retains
    // the original, case-sensitive member name recorded by the ZIP index.
    const marker = `${archive}!/`;
    return entry.displayPath?.startsWith(marker) ? entry.displayPath.slice(marker.length) : undefined;
  };
  const matches = (entry: Pick<EvidenceDirectoryEntry, "path" | "displayPath">) => {
    if (archiveSourcePath(entry.path)) {
      const name = entryMember(entry);
      return member && name !== undefined ? member === name || member.startsWith(`${name}/`) : entry.path === path;
    }
    return containsFilePath(entry.path, source);
  };
  const isTarget = (entry: Pick<EvidenceDirectoryEntry, "path" | "displayPath">) =>
    member ? entryMember(entry) === member : normalized(entry.path) === normalized(path);
  const candidates: EvidenceTreeNode[] = [];
  const visit = (nodes: EvidenceTreeNode[]) => {
    for (const node of nodes) {
      if (node.kind !== "datasource" && !node.loadMore && matches(node)) candidates.push(node);
      if (node.children) visit(node.children);
    }
  };
  visit(roots);
  let node = candidates.sort((a, b) => b.path.length - a.path.length)[0];
  if (!node) throw new Error("This file is outside the available data source folders.");
  const branches: Array<{ parent: EvidenceTreeNode; children: EvidenceTreeNode[] }> = [];
  // Start from the containing directory even when the file is already loaded.
  if (isTarget(node)) {
    const findParent = (nodes: EvidenceTreeNode[]): EvidenceTreeNode | undefined => {
      for (const parent of nodes) {
        if (parent.children?.some(child => child.id === node.id)) return parent;
        const found = parent.children && findParent(parent.children);
        if (found) return found;
      }
    };
    node = findParent(roots) ?? node;
  }
  while (true) {
    check();
    let offset = 0;
    const entries: EvidenceDirectoryEntry[] = [];
    let next: EvidenceDirectoryEntry | undefined;
    let page: DirectoryPage;
    do {
      page = await readDirectory(node, offset);
      check();
      entries.push(...page.entries);
      next = page.entries.find(matches);
      if (!next && page.archive?.hasNextPage && page.entries.length === 0) throw new Error("The archive directory could not be read completely.");
      offset = (page.archive?.offset ?? offset) + page.entries.length;
    } while (!next && page.archive?.hasNextPage);
    // Native listings are capped. Resolve the requested child directly when
    // it falls outside the first page, while retaining the visible siblings.
    if (!next && !page.archive && describePath) {
      const target = cleaned(containsFilePath(node.path, path) ? path : source);
      const parent = cleaned(node.path);
      const child = `${parent}/${target.slice(parent.length + 1).split("/")[0]}`;
      next = await describePath(child);
      check();
      if (next) {
        entries.push(next);
        page.entries.push(next);
      }
    }
    if (!next) throw new Error("The file could not be found in its source folder.");
    const children = entries.map(entry => nestedFileNode(node, entry));
    if (page.archive?.hasNextPage) children.push({ id: `${node.id}:more:${offset}`, name: "Load more entries…", path: node.path,
      kind: "directory", files: 0, loadMore: { parentId: node.id, offset } });
    branches.push({ parent: node, children });
    if (isTarget(next)) return { directory: node, entry: next, target: nestedFileNode(node, next), entries: page.entries, branches, archive: page.archive };
    node = nestedFileNode(node, next);
  }
}
