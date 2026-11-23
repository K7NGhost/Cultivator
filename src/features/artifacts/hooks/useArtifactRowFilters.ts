import { useEffect, useMemo, useState } from "react";
import { EMPTY_ARTIFACT_ROW_QUERY, type ArtifactColumnFilter, type ArtifactRowQuery } from "../utils/artifactRowFilters";

type State = ArtifactRowQuery & { scope: string };
export function useArtifactRowFilters(scope: string) {
  const [draft, setDraft] = useState<State>(() => ({ ...EMPTY_ARTIFACT_ROW_QUERY, scope }));
  const [applied, setApplied] = useState(draft);
  const current = useMemo(() => draft.scope === scope ? draft : { ...EMPTY_ARTIFACT_ROW_QUERY, scope }, [draft, scope]);
  const ready = useMemo(() => applied.scope === scope ? applied : { ...EMPTY_ARTIFACT_ROW_QUERY, scope }, [applied, scope]);
  useEffect(() => {
    setDraft(previous => previous.scope === scope ? previous : { ...EMPTY_ARTIFACT_ROW_QUERY, scope });
    setApplied(previous => previous.scope === scope ? previous : { ...EMPTY_ARTIFACT_ROW_QUERY, scope });
  }, [scope]);
  useEffect(() => {
    const timer = window.setTimeout(() => setApplied(current), 300);
    return () => window.clearTimeout(timer);
  }, [current]);
  return {
    draft: current, applied: ready, pending: JSON.stringify(current) !== JSON.stringify(ready),
    setQuery: (query: string) => setDraft({ ...current, query }),
    setColumn: (filter: ArtifactColumnFilter) => setDraft({ ...current, columnFilters: [...current.columnFilters.filter(item => item.key !== filter.key), filter] }),
    clearColumn: (key: string) => setDraft({ ...current, columnFilters: current.columnFilters.filter(item => item.key !== key) }),
    clear: () => { const empty = { ...EMPTY_ARTIFACT_ROW_QUERY, scope }; setDraft(empty); setApplied(empty); },
  };
}
export type ArtifactRowFilterControlsState = ReturnType<typeof useArtifactRowFilters>;
