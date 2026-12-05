// Settings → Usage: per provider, its limits (from the tool) and the tokens Kılavuz used.
import { useEffect, useState } from "react";
import * as api from "@/api";
import { t } from "@/i18n";
import { formatTokens, WindowRow } from "@/Subscriptions";
import { sortWindows } from "@/usage";
import { SettingCard } from "./SettingRow";

const PROVIDERS: api.Harness[] = ["claude_code", "antigravity", "opencode"];

const sum = (rows: api.TokenRow[], k: "today" | "week"): api.TokenCount =>
  rows.reduce((a, r) => ({ input: a.input + r[k].input, output: a.output + r[k].output }), { input: 0, output: 0 });

const tokens = (c: api.TokenCount) => t("usage.tokens", { input: formatTokens(c.input), output: formatTokens(c.output) });

function ProviderUsage({ id, usage, rows }: { id: api.Harness; usage?: api.Usage; rows: api.TokenRow[] }) {
  const groups = [...new Set((usage?.windows ?? []).map((w) => w.group ?? ""))];
  return (
    <SettingCard>
      <div className="flex flex-col gap-3 px-4 py-3">
        <div className="text-sm font-medium">{api.harnessName(id)}</div>
        {id === "opencode" ? (
          <p className="text-xs text-muted-foreground">{t("subs.no_limits")}</p>
        ) : usage && usage.windows.length ? (
          groups.map((g) => (
            <div key={g} className="flex flex-col gap-2">
              {g && <span className="text-xs text-muted-foreground">{g}</span>}
              {sortWindows(usage.windows.filter((w) => (w.group ?? "") === g)).map((w) => (
                <WindowRow key={`${g}-${w.kind}`} w={w} />
              ))}
            </div>
          ))
        ) : (
          <p className="text-xs text-muted-foreground">{t("usage.no_limits_yet")}</p>
        )}
        {rows.length === 0 ? (
          <p className="text-xs text-muted-foreground">{t("usage.none")}</p>
        ) : (
          <div className="flex flex-col gap-1 text-xs">
            <div className="flex justify-between"><span>{t("usage.today")}</span><span className="tabular-nums">{tokens(sum(rows, "today"))}</span></div>
            <div className="flex justify-between"><span>{t("usage.week")}</span><span className="tabular-nums">{tokens(sum(rows, "week"))}</span></div>
            <span className="mt-1 text-muted-foreground">{t("usage.by_model")}</span>
            {rows.map((r) => (
              <div key={r.model} className="flex justify-between text-muted-foreground">
                <span className="truncate pr-2">{r.model}</span>
                <span className="shrink-0 tabular-nums">{tokens(r.week)}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </SettingCard>
  );
}

/** Loads the saved readings and the token log each time it is shown (runs no tool). */
export function UsageSection() {
  const [report, setReport] = useState<api.UsageReport | null>(null);
  useEffect(() => {
    void api.usageReport().then(setReport);
  }, []);
  if (!report) return null;
  return (
    <div className="flex flex-col gap-3">
      {PROVIDERS.map((id) => (
        <ProviderUsage key={id} id={id} usage={report.usage[id]} rows={report.tokens.filter((r) => r.harness === id)} />
      ))}
    </div>
  );
}
