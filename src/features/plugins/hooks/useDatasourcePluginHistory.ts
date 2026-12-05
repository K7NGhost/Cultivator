import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { PluginRunSnapshot } from "../model/types";
import { listDatasourcePluginHistory, type DatasourcePluginHistory } from "../services/datasourcePluginHistory";

const emptyHistory: DatasourcePluginHistory = {};

export function useDatasourcePluginHistory(caseDatabasePath: string | null, datasourceId?: string) {
  const scope = JSON.stringify([caseDatabasePath, datasourceId]);
  const [state, setState] = useState<{ scope: string; history: DatasourcePluginHistory; loading: boolean; error: string | null }>();
  useEffect(() => {
    if (!caseDatabasePath || !datasourceId) return;
    let current = true;
    let revision = 0;
    const load = async () => {
      const request = ++revision;
      setState(previous => ({ scope, history: previous?.scope === scope ? previous.history : emptyHistory, loading: true, error: null }));
      try {
        const history = await listDatasourcePluginHistory(caseDatabasePath, datasourceId);
        if (current && request === revision) setState({ scope, history, loading: false, error: null });
      } catch {
        if (current && request === revision) setState({ scope, history: emptyHistory, loading: false,
          error: "Previous run history could not be loaded. You can still select plugins to run." });
      }
    };
    const subscription = listen<PluginRunSnapshot>("plugin-run-finished", ({ payload }) => {
      if (current && payload.summary.datasourceId === datasourceId) void load();
    });
    void subscription.catch(console.error);
    void load();
    return () => { current = false; void subscription.then(unlisten => unlisten()).catch(console.error); };
  }, [caseDatabasePath, datasourceId, scope]);
  if (!caseDatabasePath || !datasourceId) return { history: emptyHistory, loading: false, error: null };
  return state?.scope === scope ? state : { history: emptyHistory, loading: true, error: null };
}
