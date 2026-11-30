import type { EvidenceDirectoryEntry, EvidenceTreeNode } from "@/features/evidence";
import { archiveSourcePath, type ArchiveDirectoryPage } from "./archiveBrowser";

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
) {
  const source = archiveSourcePath(path) ?? path;
  const matches = (node: EvidenceTreeNode) => containsFilePath(node.path, path) || containsFilePath(node.path, source);
  const candidates: EvidenceTreeNode[] = [];
  const visit = (nodes: EvidenceTreeNode[]) => {
    for (const node of nodes) {
      if (node.kind !== "datasource" && !node.loadMore && matches(node)) candidates.push(node);
      if (node.children) visit(node.children);
    }
  };
  visit(roots);
  let node = candidates.sort((a, b) => b.path.length - a.path.length)[0];
  if (!node) throw new Error("This image is outside the available data source folders.");
  const branches: Array<{ parent: EvidenceTreeNode; children: EvidenceTreeNode[] }> = [];
  // Start from the containing directory even when the file is already loaded.
  if (normalized(node.path) === normalized(path)) {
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
      next = page.entries.find(entry => matches({ ...entry, files: 0 }));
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
    if (!next) throw new Error("The image could not be found in its source folder.");
    const children = entries.map(entry => nestedFileNode(node, entry));
    if (page.archive?.hasNextPage) children.push({ id: `${node.id}:more:${offset}`, name: "Load more entries…", path: node.path,
      kind: "directory", files: 0, loadMore: { parentId: node.id, offset } });
    branches.push({ parent: node, children });
    if (normalized(next.path) === normalized(path)) return { directory: node, entry: next, entries: page.entries, branches, archive: page.archive };
    node = nestedFileNode(node, next);
  }
}
