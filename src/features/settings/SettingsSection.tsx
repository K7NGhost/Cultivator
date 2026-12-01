import { useId, type ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

type SettingsSectionProps = {
  title: string;
  description: string;
  icon: LucideIcon;
  status?: ReactNode;
  children: ReactNode;
};

/** DaisyUI disclosure; keep forms mounted so closing a drawer preserves drafts. */
export function SettingsSection({ title, description, icon: Icon, status, children }: SettingsSectionProps) {
  const id = useId();
  return (
    <details className="collapse collapse-arrow rounded-sm border bg-background text-xs">
      <summary
        aria-label={title}
        aria-describedby={`${id}-description${status ? ` ${id}-status` : ""}`}
        className="collapse-title min-h-0 py-2.5 pl-3 pr-9 text-xs transition-colors hover:bg-muted/40 focus-visible:outline-2 focus-visible:outline-ring after:top-1/2 after:right-3 after:size-1.5"
      >
        <span className="flex items-center gap-2.5">
          <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
          <span className="min-w-0 flex-1">
            <span className="block font-medium">{title}</span>
            <span id={`${id}-description`} className="mt-0.5 block text-[11px] font-normal text-muted-foreground">{description}</span>
          </span>
          {status && <span id={`${id}-status`} className="max-w-40 shrink-0 break-words text-right text-[11px] font-normal text-muted-foreground">{status}</span>}
        </span>
      </summary>
      <div className="collapse-content px-3 text-xs">
        <div className="grid min-w-0 gap-3 border-t pt-3">{children}</div>
      </div>
    </details>
  );
}
