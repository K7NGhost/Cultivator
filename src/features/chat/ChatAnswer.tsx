import { Fragment, memo, useMemo } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import type { EvidenceSource } from "./chatApi";
import { rehypeEvidenceCitations } from "./evidenceCitations";
import "./chatMarkdown.css";

export const ChatAnswer = memo(function ChatAnswer({ text, sources, select }: { text: string; sources: EvidenceSource[]; select: (source: EvidenceSource) => void }) {
  const evidence = useMemo(() => new Map(sources.map(source => [source.id, source])), [sources]);
  const citations = useMemo(() => rehypeEvidenceCitations(new Set(evidence.keys())), [evidence]);
  const components = useMemo<Components>(() => ({
    a: ({ children, href, node }) => {
      const identifiers = node?.properties.dataEvidenceIds;
      if (typeof identifiers === "string") {
        const references = identifiers.split(",").map(id => evidence.get(id));
        if (references.every(source => source !== undefined)) {
          return <>{references.map((source, position) => <Fragment key={`${source.id}-${position}`}>
            <button type="button" className="mx-0.5 inline-flex rounded-sm border bg-primary/10 px-1 text-xs font-medium text-primary hover:bg-primary/20" title={source.source} aria-label={`View evidence ${source.id}`} onClick={() => select(source)}>{source.id}</button>
          </Fragment>)}</>;
        }
      }
      if (href?.startsWith("#")) return <a href={href} onClick={event => {
        event.preventDefault();
        const container = event.currentTarget.closest(".chat-markdown");
        const target = container && Array.from(container.querySelectorAll("[id]")).find(element => `#${encodeURIComponent(element.id)}` === href || `#${element.id}` === href);
        target?.scrollIntoView({ block: "nearest" });
      }}>{children}</a>;
      if (href && /^https?:\/\//i.test(href)) return <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>;
      return <span>{children}</span>;
    },
    // Image evidence uses the verified preview and shared blur controls. Model
    // Markdown must not load arbitrary remote/local images while rendering.
    img: ({ alt }) => <span>{alt || "Image reference"}</span>,
    table: ({ children }) => <div className="chat-markdown-table"><table>{children}</table></div>,
  }), [evidence, select]);
  return <div className="chat-markdown min-w-0 break-words text-sm leading-7 select-text">
    <Markdown remarkPlugins={[remarkGfm]} rehypePlugins={[citations]} components={components}>{text}</Markdown>
  </div>;
});
