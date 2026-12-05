// Settings as a full page: sidebar (back, search, sections) and the chosen section's rows in a card.
import { useEffect, useMemo, useState } from "react";
import { ArrowLeftIcon, SearchIcon } from "lucide-react";
import * as api from "@/api";
import { t } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useProviders } from "@/ProviderCard";
import { cn } from "@/lib/utils";
import { ROWS, SECTIONS, rowDesc, rowText, rowTitle, type RowCtx, type RowDef, type SectionId } from "./rows";
import { filterRows, visibleRows } from "./search";
import { SettingCard, SettingRow } from "./SettingRow";
import { useApplySetting } from "./useApplySetting";
import { UsageSection } from "./UsageSection";

function Rows({ rows, ctx }: { rows: RowDef[]; ctx: RowCtx }) {
  return (
    <SettingCard>
      {rows.map((r) => (
        <SettingRow key={r.id} id={r.id} title={rowTitle(r.id)} desc={r.desc ? r.desc(ctx) : rowDesc(r.id)} control={r.render(ctx)} wide={r.wide} />
      ))}
    </SettingCard>
  );
}

export function SettingsPage({
  settings,
  status,
  onBack,
  onApplied,
  onSaved,
  onStatus,
  focusSection,
  focusProvider,
}: {
  settings: api.Settings;
  status: api.StatusDto;
  onBack: () => void;
  /** A change was saved: show these settings right away. */
  onApplied: (s: api.Settings) => void;
  onSaved: () => Promise<void>;
  onStatus?: () => void;
  focusSection?: SectionId;
  focusProvider?: api.ProviderId | null;
}) {
  const providers = useProviders(onStatus);
  const apply = useApplySetting(onApplied, onSaved);
  const [section, setSection] = useState<SectionId>(focusSection ?? "general");
  const [query, setQuery] = useState("");
  const [lists, setLists] = useState<RowCtx["lists"]>({ mics: [], tr: [], en: [] });

  useEffect(() => {
    void Promise.all([api.listMics(), api.listVoices("tr"), api.listVoices("en")]).then(([mics, tr, en]) => setLists({ mics, tr, en }));
  }, []);
  useEffect(() => {
    if (focusSection) setSection(focusSection);
  }, [focusSection]);
  // Opened from a "Sign in" toast or the model picker: bring that provider's card into view.
  useEffect(() => {
    if (!focusProvider) return;
    const id = setTimeout(() => document.getElementById(`provider-card-${focusProvider}`)?.scrollIntoView({ block: "center", behavior: "smooth" }), 150);
    return () => clearTimeout(id);
  }, [focusProvider, providers.statuses.length]);

  const ctx: RowCtx = { settings, status, apply, lists, providers };
  const rows = useMemo(() => visibleRows(ROWS, settings.developer_mode), [settings.developer_mode]);
  const found = useMemo(() => filterRows(rows, query, rowText), [rows, query]);
  const searching = query.trim() !== "";

  return (
    <div className="flex min-h-0 flex-1">
      <aside className="flex w-60 shrink-0 flex-col gap-3 border-r bg-background/40 p-3">
        <div className="flex items-center gap-1">
          <Button variant="ghost" size="icon-sm" aria-label={t("settings.back")} onClick={onBack}>
            <ArrowLeftIcon />
          </Button>
          <h1 className="text-base font-semibold">{t("settings.title")}</h1>
        </div>
        <div className="relative">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input className="h-8 rounded-full pl-8 text-sm" value={query} placeholder={t("settings.search")} onChange={(e) => setQuery(e.target.value)} />
        </div>
        <nav className="flex flex-col gap-0.5">
          {SECTIONS.map((s) => (
            <button
              key={s.id}
              type="button"
              onClick={() => {
                setSection(s.id);
                setQuery("");
              }}
              className={cn(
                "flex items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:ring-3 focus-visible:ring-ring/40",
                !searching && section === s.id && "bg-accent",
              )}
            >
              <s.icon className="size-4 text-muted-foreground" />
              {t(`settings.section.${s.id}`)}
            </button>
          ))}
        </nav>
      </aside>
      <main className="min-w-0 flex-1 overflow-y-auto p-6 select-text">
        <div className="mx-auto flex max-w-2xl flex-col gap-5">
          {searching ? (
            found.length === 0 ? (
              <p className="text-sm text-muted-foreground">{t("settings.no_match")}</p>
            ) : (
              SECTIONS.filter((s) => found.some((r) => r.section === s.id)).map((s) => (
                <section key={s.id} className="flex flex-col gap-2">
                  <h2 className="text-sm font-semibold">{t(`settings.section.${s.id}`)}</h2>
                  <Rows rows={found.filter((r) => r.section === s.id)} ctx={ctx} />
                </section>
              ))
            )
          ) : (
            <>
              <h1 className="text-2xl font-semibold">{t(`settings.section.${section}`)}</h1>
              {section === "usage" ? <UsageSection /> : <Rows rows={rows.filter((r) => r.section === section)} ctx={ctx} />}
            </>
          )}
        </div>
      </main>
    </div>
  );
}
