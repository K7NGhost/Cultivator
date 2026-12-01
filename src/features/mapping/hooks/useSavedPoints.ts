import { useCallback, useEffect, useMemo, useState } from "react";
import { deleteSavedPoints, listSavedPoints, savePoints, type PointKind, type PointSnapshot, type SavedPointSelection } from "../services/savedPoints";

export function useSavedPoints(database: string, kind: PointKind, active: boolean) {
  const [selections, setSelections] = useState<SavedPointSelection[]>([]);
  const [selectedId, setSelectedId] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const refresh = useCallback(async () => {
    try { setSelections(await listSavedPoints(database, kind)); }
    catch (error) { setMessage(String(error)); }
  }, [database, kind]);
  useEffect(() => { if (active) void refresh(); }, [active, refresh]);
  const selection = selections.find(item => item.id === selectedId);
  const snapshot = useMemo<PointSnapshot | undefined>(() => {
    try { return selection ? JSON.parse(selection.payload) as PointSnapshot : undefined; } catch { return undefined; }
  }, [selection]);
  async function save(value: PointSnapshot | (() => Promise<PointSnapshot>)) {
    setBusy(true); setMessage("");
    try { await savePoints(database, kind, name, typeof value === "function" ? await value() : value); await refresh(); setName(""); setMessage("Points saved to this case. Include this selection from Reports."); }
    catch (error) { setMessage(String(error)); }
    finally { setBusy(false); }
  }
  async function remove() {
    if (!selection) return;
    setBusy(true);
    try { await deleteSavedPoints(database, selection.id); setSelectedId(""); await refresh(); setMessage("Saved selection removed. Existing reports are unchanged."); }
    catch (error) { setMessage(String(error)); }
    finally { setBusy(false); }
  }
  return { selections, selectedId, setSelectedId, snapshot, name, setName, busy, message, save, remove };
}
