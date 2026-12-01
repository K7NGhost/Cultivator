import { Link } from "react-router-dom";
import { FolderTree } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import type { FileLocationTarget } from "../services/sourceFileLocation";

export function OpenInFileTree({ targets }: { targets: FileLocationTarget[] }) {
  if (!targets.length) return null;
  if (targets.length === 1) return <Button asChild type="button" variant="outline" size="xs"><Link to={targets[0].url} title={targets[0].label}><FolderTree className="size-3.5" />Open in file tree</Link></Button>;
  return <DropdownMenu><DropdownMenuTrigger asChild><Button type="button" variant="outline" size="xs"><FolderTree className="size-3.5" />Open in file tree</Button></DropdownMenuTrigger>
    <DropdownMenuContent align="start" className="max-h-80 max-w-[min(36rem,90vw)] overflow-auto">
      {targets.map((target,index) => <DropdownMenuItem key={target.url} asChild><Link to={target.url} title={target.label} className="block whitespace-normal break-words text-xs [overflow-wrap:anywhere]">Source {index + 1}: {target.label}</Link></DropdownMenuItem>)}
    </DropdownMenuContent>
  </DropdownMenu>;
}
