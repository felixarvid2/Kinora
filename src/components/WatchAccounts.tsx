import { lazy, Suspense, useState } from "react";
import { BookOpenCheck, History } from "lucide-react";
import { t } from "@/i18n";
import { inTauri } from "@/services/backend";
import type { Service } from "@/services/watchHistory";
import { Dialog } from "./Dialog";
import { ServiceRow } from "./StreamConnections";

const WatchConnection = lazy(() => import("./WatchConnection"));

export function WatchAccounts() {
  const [service, setService] = useState<Service>();
  return (
    <>
      <ServiceRow icon={History} title="Trakt" onClick={() => setService("trakt")}
        description={t("Compare watched movies and episodes by IMDb ID.")} />
      <ServiceRow icon={BookOpenCheck} title="AniList" onClick={() => setService("anilist")}
        description={t("Compare an anime movie or season with your list.")} />
      <Dialog open={!!service} onClose={() => setService(undefined)}
        title={service === "anilist" ? "AniList" : "Trakt"}>
        {service && (inTauri() ? (
          <Suspense fallback={<p>{t("Loading…")}</p>}>
            <WatchConnection key={service} service={service} />
          </Suspense>
        ) : <p>{t("Open the Kinora app to connect a watch history account.")}</p>)}
      </Dialog>
    </>
  );
}
