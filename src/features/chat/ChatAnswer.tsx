import { Fragment } from "react";
import type { EvidenceSource } from "./chatApi";

export function ChatAnswer({ text, sources, select }: { text: string; sources: EvidenceSource[]; select: (source: EvidenceSource) => void }) {
  return <div className="whitespace-pre-wrap break-words text-sm leading-7 select-text">{text.split(/(\[E\d+(?:\s*[,;]\s*E\d+)*\])/g).map((part, index) => {
    if (!/^\[E\d+(?:\s*[,;]\s*E\d+)*\]$/.test(part)) return <Fragment key={index}>{part}</Fragment>;
    const references = part.slice(1, -1).split(/\s*[,;]\s*/).map(id => sources.find(source => source.id === id));
    if (references.some(source => !source)) return <Fragment key={index}>{part}</Fragment>;
    return <Fragment key={index}>{references.map((source, position) => source && <button key={`${source.id}-${position}`} className="mx-0.5 inline-flex rounded-sm border bg-primary/10 px-1 text-xs font-medium text-primary hover:bg-primary/20" title={source.source} onClick={() => select(source)}>{source.id}</button>)}</Fragment>;
  })}</div>;
}
