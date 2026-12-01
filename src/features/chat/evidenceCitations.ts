import type { Element, ElementContent, Root } from "hast";

/** Turn verified citation tokens into renderer-owned links after Markdown parsing. */
export function rehypeEvidenceCitations(identifiers: ReadonlySet<string>) {
  return () => (tree: Root) => {
    function split(value: string): ElementContent[] | null {
      const parts: ElementContent[] = [];
      let offset = 0;
      for (const match of value.matchAll(/\[E\d+(?:\s*[,;]\s*E\d+)*\]/g)) {
        const ids = match[0].slice(1, -1).split(/\s*[,;]\s*/);
        if (!ids.every(id => identifiers.has(id))) continue;
        const start = match.index;
        if (start > offset) parts.push({ type: "text", value: value.slice(offset, start) });
        parts.push({ type: "element", tagName: "a", properties: {
          href: `#cultivator-evidence-${ids.join("-")}`, dataEvidenceIds: ids.join(","),
        }, children: [{ type: "text", value: match[0] }] });
        offset = start + match[0].length;
      }
      if (!parts.length) return null;
      if (offset < value.length) parts.push({ type: "text", value: value.slice(offset) });
      return parts;
    }

    function walk(node: Root | Element) {
      for (let index = 0; index < node.children.length; index++) {
        const child = node.children[index];
        if (child.type === "text") {
          const parts = split(child.value);
          if (parts) {
            node.children.splice(index, 1, ...parts);
            index += parts.length - 1;
          }
        } else if (child.type === "element" && !["a", "code", "pre"].includes(child.tagName)) {
          walk(child);
        }
      }
    }
    walk(tree);
  };
}
