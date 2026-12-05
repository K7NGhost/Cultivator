import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useNavigate } from "react-router-dom";
import { useCases } from "@/features/cases";
import { Button } from "@/components/ui/button";
import { Table, TableHeader, TableBody, TableRow, TableHead, TableCell } from "@/components/ui/table";
import { fileLocationUrl } from "@/features/files/services/fileLocation";

import {DiscoveryInspector} from "./DiscoveryInspector";
import {DiscoveryComparison} from "./DiscoveryComparison";
import {DiscoveryFiles} from "./DiscoveryFiles";
import {Tabs,TabsList,TabsTrigger} from "@/components/ui/tabs";

type Candidate = {kind:string;fileId:string;priority:number;observations:string[]; id:string; path:string; datasource:string; tableName:string; coverage:string; status:string; columns:{name:string;declared_type:string;primary_key:boolean}[]; error:string|null };
type Dashboard = { files:number; databases:number; inspected:number; errors:number; candidates:number; reviewed:number; rows:Candidate[] };
export function DiscoveryPage() {
 const {activeCase}=useCases(); const database=activeCase?.databasePath;
 const [data,setData]=useState<Dashboard>(); const [selected,setSelected]=useState<Candidate>();
 const [error,setError]=useState(""); const [running,setRunning]=useState(false); const [offset,setOffset]=useState(0);
 const [processed,setProcessed]=useState(0);
 const [view,setView]=useState("candidates");
 const [filter,setFilter]=useState(""); const stop=useRef(false); const epoch=useRef(0); const navigate=useNavigate();
 useEffect(()=>{stop.current=true;epoch.current++;setData(undefined);setSelected(undefined);setOffset(0);setRunning(false);setError("");return()=>{stop.current=true;epoch.current++;};},[database]);
 useEffect(()=>{let current=true;if(database)invoke<Dashboard>("discovery_dashboard",{caseDatabasePath:database,offset}).then(value=>{if(current)setData(value);}).catch(e=>{if(current)setError(String(e));});return()=>{current=false;};},[database,offset,running]);
 async function scan(){if(!database)return;const token=epoch.current;stop.current=false;setRunning(true);setProcessed(0);setError("");try{
  do { const result=await invoke<{done:boolean;processed:number}>("discovery_scan",{caseDatabasePath:database});if(epoch.current!==token)return;
   setProcessed(value=>value+result.processed);if(result.done)break;
   await new Promise(resolve=>setTimeout(resolve,100));
  }while(!stop.current);
 }catch(e){if(epoch.current===token)setError(String(e));}finally{if(epoch.current===token)setRunning(false);}}
 async function review(status:string){if(!database||!selected)return;try{await invoke("discovery_review",{caseDatabasePath:database,candidateId:selected.id,status});setSelected({...selected,status});setData(await invoke<Dashboard>("discovery_dashboard",{caseDatabasePath:database,offset}));}catch(e){setError(String(e));}}
 if(!database)return <div className="p-2 text-xs text-muted-foreground">Open a case to inspect discovery coverage.</div>;
 return <div className="flex h-full min-h-0 flex-col text-xs">
  <header className="flex h-9 shrink-0 items-center gap-2 border-b px-2"><strong>Discovery</strong><Tabs value={view} onValueChange={setView}><TabsList className="h-7"><TabsTrigger value="candidates" className="text-xs">Candidates</TabsTrigger><TabsTrigger value="files" className="text-xs">Files / errors</TabsTrigger><TabsTrigger value="compare" className="text-xs">Compare extractions</TabsTrigger></TabsList></Tabs>
   <Button size="sm" variant="outline" disabled={running} onClick={()=>void scan()}>Scan / resume inventory</Button>
   {running&&<><span className="tabular-nums">Processed this run: {processed.toLocaleString()}</span><span className="loading loading-spinner loading-xs"/><Button size="sm" variant="outline" onClick={()=>{stop.current=true;}}>Pause after current page</Button></>}
   <label className="ml-auto">Filter this page <input className="input input-xs w-48 rounded-sm bg-background text-foreground" value={filter} onChange={e=>setFilter(e.target.value)} /></label>
  </header>
  <p className="border-b bg-muted/30 px-2 py-1 text-muted-foreground">Deterministic coverage review. Uses the existing filesystem index. Raw archive members absent from that index are outside this pass. Coverage unknown means provenance is insufficient, not that no parser exists.</p>
  {data&&<div className="flex flex-wrap gap-4 border-b px-2 py-2"><span>Inventory observed: {data.files}</span><span>SQLite databases: {data.databases}</span><span>Schemas inspected: {data.inspected}</span><span>Inspection errors: {data.errors}</span><span>Candidates: {data.candidates}</span><span>Reviewed: {data.reviewed}</span></div>}
  {error&&<p role="alert" className="border-b px-2 py-1 text-destructive">{error}</p>}
  {view==="compare"?<div className="min-h-0 flex-1"><DiscoveryComparison key={database} database={database}/></div>:view==="files"?<div className="min-h-0 flex-1"><DiscoveryFiles key={database} database={database} revision={running}/></div>:<div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_22rem]">
   <div className="min-h-0 overflow-auto"><Table><TableHeader><TableRow><TableHead>Priority</TableHead><TableHead>Structure / file observation</TableHead><TableHead>Source</TableHead><TableHead>Coverage</TableHead><TableHead>Review</TableHead></TableRow></TableHeader><TableBody>
    {data?.rows.filter(r=>`${r.path} ${r.tableName} ${r.coverage} ${r.status}`.toLowerCase().includes(filter.toLowerCase())).map(r=><TableRow key={r.id} onClick={()=>setSelected(r)} tabIndex={0} onKeyDown={e=>{if(e.key==='Enter')setSelected(r);}} aria-selected={selected?.id===r.id} className="h-8 cursor-pointer"><TableCell className="py-1" title={r.observations?.join("; ")}>{r.priority}</TableCell><TableCell className="py-1">{r.tableName}</TableCell><TableCell className="max-w-80 truncate py-1" title={r.path}>{r.path}</TableCell><TableCell className="py-1">{r.coverage}</TableCell><TableCell className="py-1">{r.status}</TableCell></TableRow>)}
   </TableBody></Table>{data?.rows.length===0&&<p className="p-2 text-muted-foreground">No table candidates in this page. Scan indexed evidence to discover SQLite schemas.</p>}</div>
   <aside className="overflow-auto border-l p-2">{selected?<><h2 className="font-medium">{selected.tableName}</h2><p className="my-2 break-all">{selected.path}</p><p>Datasource: {selected.datasource}</p>{selected.error&&<p role="alert" className="my-2 text-destructive">{selected.error}</p>}<p className="my-2">{selected.coverage}. No assertion of exhaustive record recovery.</p>
    <Button size="sm" variant="outline" onClick={()=>navigate(fileLocationUrl(selected.path))}>Open source</Button><ul className="mt-2 space-y-1">{selected.observations?.map(reason=><li key={reason}>{reason}</li>)}</ul>
    <Table className="mt-2"><TableHeader><TableRow><TableHead>Column</TableHead><TableHead>Declared type</TableHead></TableRow></TableHeader><TableBody>{selected.columns.map(c=><TableRow key={c.name}><TableCell className="py-1">{c.name}{c.primary_key?' (primary key)':''}</TableCell><TableCell className="py-1">{c.declared_type||'Unspecified'}</TableCell></TableRow>)}</TableBody></Table>
    <p className="my-2 text-muted-foreground">Review records candidate relevance only. Accepting does not validate semantics, install a parser, or create artifacts.</p><div className="flex gap-1">{['Accepted','Rejected','Inconclusive'].map(s=><Button key={s} size="sm" variant="outline" onClick={()=>void review(s)}>{s}</Button>)}</div>
    <DiscoveryInspector key={database+selected.id} database={database} candidateId={selected.id} fileId={selected.fileId} fileObservation={selected.kind==="File observation"}/>
   </>:<p className="text-muted-foreground">Select a table to inspect its columns and source.</p>}</aside>
  </div>}
  {view==="candidates"&&<footer className="flex items-center gap-2 border-t px-2 py-1"><Button size="sm" variant="ghost" disabled={offset===0||running} onClick={()=>setOffset(Math.max(0,offset-100))}>Previous</Button><span>{offset+1}-{offset+(data?.rows.length??0)}</span><Button size="sm" variant="ghost" disabled={!data||offset+100>=data.candidates||running} onClick={()=>setOffset(offset+100)}>Next</Button><span className="ml-auto text-muted-foreground">Profiles are cached; interrupted passes resume from the last committed file.</span></footer>}
 </div>;
}
