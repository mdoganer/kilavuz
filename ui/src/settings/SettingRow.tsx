import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** One setting: title and grey description on the left, its control on the right. A wide row puts its
 *  control under the text, across the card. Rows sit in a card and are divided by a line. */
export function SettingRow({ id, title, desc, control, wide }: { id: string; title: string; desc: string; control: ReactNode; wide?: boolean }) {
  return (
    <div id={`setting-${id}`} className={cn("flex gap-4 px-4 py-3", wide ? "flex-col" : "items-center")}>
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium">{title}</div>
        <div className="text-xs leading-relaxed text-muted-foreground">{desc}</div>
      </div>
      <div className={wide ? "" : "shrink-0"}>{control}</div>
    </div>
  );
}

export function SettingCard({ children }: { children: ReactNode }) {
  return <div className="divide-y divide-border rounded-xl border bg-card/40">{children}</div>;
}
