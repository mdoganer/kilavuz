// First-run screen: connect one AI before the main view. Three provider cards.
import { t } from "@/i18n";
import { Button } from "@/components/ui/button";
import { ProviderCard, useProviders } from "@/ProviderCard";

export function ConnectScreen({ onDone, onStatus }: { onDone: () => void; onStatus?: () => void }) {
  const { statuses, live, refresh } = useProviders(onStatus);
  const any = statuses.some((p) => p.connected_at != null || live[p.id]?.step === "connected");
  return (
    <div className="m-auto flex w-full max-w-sm flex-col gap-3 overflow-y-auto py-2">
      <div className="text-center">
        <h2 className="text-base font-medium">{t("connect.title")}</h2>
        <p className="text-xs text-muted-foreground">{t("connect.intro")}</p>
      </div>
      {statuses.map((p) => (
        <ProviderCard key={p.id} p={p} live={live[p.id]} inSettings={false} onRefresh={() => void refresh()} />
      ))}
      <Button variant={any ? "default" : "ghost"} size="sm" className="self-center" onClick={onDone}>
        {t(any ? "connect.continue" : "connect.skip")}
      </Button>
    </div>
  );
}
