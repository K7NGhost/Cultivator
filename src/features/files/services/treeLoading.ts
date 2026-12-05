import type { EvidenceTreeNode } from "@/features/evidence";
import { isBrowsableDirectory, isBrowsableZip } from "./archiveBrowser";

export type TreeChildLoadState = { status: "loading" } | { status: "error"; message: string };
export type TreeChildLoadStates = Record<string, TreeChildLoadState | undefined>;

export function needsTreeChildren(node: EvidenceTreeNode) {
  return !node.loadMore && isBrowsableDirectory(node) && node.children === undefined &&
    (isBrowsableZip(node) || node.childCount == null || node.childCount > 0 || node.files > 0);
}

/** Only open branches with open ancestors are visible and need hydration. */
export function openUnloadedTreeNodes(nodes: EvidenceTreeNode[], isOpen: (id: string) => boolean, states: TreeChildLoadStates): EvidenceTreeNode[] {
  const pending: EvidenceTreeNode[] = [];
  const visit = (branch: EvidenceTreeNode[]) => {
    for (const node of branch) {
      if (!isOpen(node.id)) continue;
      if (needsTreeChildren(node) && !states[node.id]) pending.push(node);
      if (node.children) visit(node.children);
    }
  };
  visit(nodes);
  return pending;
}
