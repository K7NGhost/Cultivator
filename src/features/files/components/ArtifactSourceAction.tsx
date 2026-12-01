import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { OpenInFileTree } from "./OpenInFileTree";
import { sourceFileLocations } from "../services/sourceFileLocation";

export function ArtifactSourceAction({ databasePath, artifactId, evidence, fallback, metadata }: {
  databasePath?: string; artifactId?: string; evidence?: unknown; fallback?: string; metadata?: unknown;
}) {
  const key = `${databasePath}:${artifactId}`;
  const enabled = !!databasePath && !!artifactId && metadata === undefined;
  const [result, setResult] = useState<{ key: string; value?: unknown; error?: string }>();
  const [retry,setRetry] = useState(0);
  useEffect(() => {
    if (!enabled) return;
    let disposed=false;
    setResult(undefined);
    void invoke<unknown>("artifact_source_metadata",{caseDatabasePath:databasePath,artifactId})
      .then(value => { if(!disposed)setResult({key,value}); })
      .catch(error => { if(!disposed)setResult({key,error:String(error)}); });
    return () => { disposed=true; };
  },[databasePath,artifactId,key,enabled,retry]);
  if (enabled && result?.key !== key) return <span className="text-[11px] text-muted-foreground" role="status">Locating original source…</span>;
  if (enabled && result?.error) return <span role="alert" className="text-[11px] text-destructive">Could not locate artifact source. <button type="button" className="underline" onClick={()=>setRetry(value=>value+1)}>Retry</button></span>;
  return <OpenInFileTree targets={sourceFileLocations([evidence, enabled ? result?.value : metadata],fallback)} />;
}
