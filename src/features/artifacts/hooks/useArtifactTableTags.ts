import { useEffect, useRef, useState } from "react";
import {
  loadArtifactTableTags, setArtifactTableTag, subscribeArtifactTagChanges,
  type ArtifactTableScope, type ArtifactTableTags,
} from "../services/artifactTagRepository";

const message = (error: unknown) => error instanceof Error ? error.message : String(error);

/** Table-wide tags: one backend call tags every row, however many the table holds. */
export function useArtifactTableTags(databasePath: string, viewKey: string, scope: ArtifactTableScope, enabled: boolean) {
  const [state, setState] = useState<ArtifactTableTags | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);
  const version = useRef(0);
  const writing = useRef(false);
  const scopeKey = JSON.stringify(scope);

  useEffect(() => subscribeArtifactTagChanges(databasePath, () => { if (!writing.current) setRetry((value) => value + 1); }), [databasePath]);
  useEffect(() => {
    const current = ++version.current;
    setState(null); setError("");
    if (enabled && viewKey) {
      void loadArtifactTableTags(databasePath, viewKey, JSON.parse(scopeKey) as ArtifactTableScope)
        .then((result) => { if (version.current === current) setState(result); })
        .catch((error: unknown) => { if (version.current === current) setError(message(error)); });
    }
    return () => { version.current++; };
  }, [databasePath, viewKey, scopeKey, enabled, retry]);

  async function assign(tagName: string, assigned: boolean) {
    if (writing.current) throw new Error("Wait for the current tag change to finish.");
    const current = version.current;
    writing.current = true; setBusy(true); setError("");
    try {
      const result = await setArtifactTableTag(databasePath, viewKey, JSON.parse(scopeKey) as ArtifactTableScope, tagName, assigned);
      if (version.current === current) setState(result);
    } catch (error) {
      if (version.current === current) setError(message(error));
      throw error;
    } finally { writing.current = false; setBusy(false); }
  }

  return { state, ready: state !== null, busy, error, assign, refresh: () => setRetry((value) => value + 1) };
}
