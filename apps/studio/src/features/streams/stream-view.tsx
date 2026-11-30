import { useMutation, useQueryClient } from "@tanstack/react-query";
import { live, toMillis } from "@tokuly/api";
import { storeStream } from "@tokuly/core/live";
import { ExternalLink, Pencil, Play, Square, Swords, Wifi, WifiOff } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button, IconButton } from "#/components/button";
import { ConfirmDialog } from "#/components/dialog";
import { streamClient } from "#/lib/api";
import { cn } from "#/lib/cn";
import { WEB_URL } from "#/lib/config";
import { openInBrowser } from "#/lib/desktop";
import { errorMessage } from "#/lib/errors";
import { SidePanel } from "../audience/side-panel";
import { useStudioRoom } from "../chat/room";
import { PollsPanel } from "../polls/polls-panel";
import { EditStreamDialog } from "./edit-dialog";
import { IngestPanel } from "./ingest-panel";
import { PublishPanel } from "./publish-panel";
import { useStream } from "./queries";
import { RaidDialog } from "./raid-dialog";
import { ReportPanel } from "./report-panel";
import { StatsBar } from "./stats-bar";
import { StatusChip } from "./status-chip";

const { StreamStatus } = live;

/** One stream of the streamer: its numbers, its encoder settings and its chat, side by side. */
export function StreamView({ streamId }: { streamId: string }) {
  const { t } = useTranslation("live");
  const query = useStream(streamId);
  if (query.isPending) return <div className="m-6 h-24 animate-pulse rounded-card bg-surface-2" />;
  const stream = query.data;
  if (!stream?.viewer?.isOwner)
    return <p className="m-6 text-sm font-bold text-ink-soft">{t("studio.notYours")}</p>;
  return <Room key={stream.summary?.id} stream={stream} />;
}

function Room({ stream }: { stream: live.Stream }) {
  const { t } = useTranslation("studio");
  useStudioRoom(stream);
  const [editing, setEditing] = useState(false);
  const summary = stream.summary;
  if (!summary) return null;
  const ended = summary.status === StreamStatus.ENDED;
  return (
    <div className="flex h-full min-h-0" data-testid="stream-view" data-status={summary.status}>
      <div className="min-w-0 flex-1 overflow-y-auto p-5">
        <div className="mx-auto flex max-w-3xl flex-col gap-4">
          <header className="flex items-start gap-3">
            <div className="min-w-0 flex-1">
              <h1 className="text-xl leading-snug font-black">{summary.title}</h1>
              <div className="mt-1.5 flex items-center gap-2">
                <StatusChip
                  status={summary.status}
                  encoderConnected={stream.studio?.encoderConnected}
                />
                {summary.scheduledAt && summary.status === StreamStatus.UPCOMING && (
                  <ScheduledAt atMs={toMillis(summary.scheduledAt)} />
                )}
              </div>
            </div>
            <IconButton label={t("live:form.editTitle")} onClick={() => setEditing(true)}>
              <Pencil />
            </IconButton>
            <IconButton
              label={t("stream.openPage")}
              onClick={() => void openInBrowser(`${WEB_URL}/live/${summary.shortId}`)}
            >
              <ExternalLink />
            </IconButton>
            <EditStreamDialog stream={stream} open={editing} onClose={() => setEditing(false)} />
          </header>
          <StatsBar stream={stream} />
          {!ended && <Controls stream={stream} />}
          {!ended && <Broadcast streamId={summary.id} />}
          {/* A stream called off before it went on air has nothing to report. */}
          {ended && summary.startedAt && <ReportPanel streamId={summary.id} />}
          <PollsPanel stream={stream} />
        </div>
      </div>
      <aside className="w-[26rem] shrink-0 border-l-2 border-line bg-surface">
        <SidePanel stream={stream} />
      </aside>
    </div>
  );
}

function ScheduledAt({ atMs }: { atMs: number }) {
  const { t, i18n } = useTranslation("live");
  return (
    <span className="text-xs font-bold text-ink-soft">
      {t("upcoming.startsAt", {
        time: new Date(atMs).toLocaleString(i18n.language, {
          dateStyle: "medium",
          timeStyle: "short",
        }),
      })}
    </span>
  );
}

/** The encoder's state and what the streamer can do now: go on air, end, or call it off. */
function Controls({ stream }: { stream: live.Stream }) {
  const { t } = useTranslation("studio");
  const queryClient = useQueryClient();
  const summary = stream.summary;
  const streamId = summary?.id ?? "";
  const onAir = summary?.status === StreamStatus.LIVE;
  const connected = Boolean(stream.studio?.encoderConnected);
  const [ending, setEnding] = useState(false);
  const [raiding, setRaiding] = useState(false);
  const start = useMutation({
    mutationFn: () => streamClient().startStream({ streamId }),
    onSuccess: ({ stream: started }) => {
      storeStream(queryClient, started);
      toast.success(t("live:control.started"));
    },
    onError: (error) => toast.error(errorMessage(error)),
  });
  const end = useMutation({
    mutationFn: () => streamClient().endStream({ streamId }),
    onSuccess: ({ stream: ended }) => {
      storeStream(queryClient, ended);
      setEnding(false);
      toast.success(t(onAir ? "live:control.ended" : "live:control.cancelled"));
    },
    onError: (error) => toast.error(errorMessage(error)),
  });
  return (
    <div className="flex flex-wrap items-center gap-2">
      <p
        className={cn(
          "flex h-11 items-center gap-2 rounded-full px-4 text-sm font-bold",
          connected ? "bg-lime text-[#17122b]" : "bg-surface-2 text-ink-soft",
        )}
        data-testid="encoder-state"
        data-connected={connected}
      >
        {connected ? <Wifi className="size-4" /> : <WifiOff className="size-4" />}
        {connected
          ? t("live:control.encoderConnected", {
              protocol: (stream.studio?.encoderProtocol || "").toUpperCase(),
            })
          : t("live:control.encoderWaiting")}
      </p>
      <span className="flex-1" />
      {!onAir && connected && !stream.studio?.autoStart && (
        <Button
          variant="live"
          icon={<Play className="fill-current" />}
          loading={start.isPending}
          onClick={() => start.mutate()}
        >
          {t("stream.goLive")}
        </Button>
      )}
      {onAir && (
        <Button variant="secondary" icon={<Swords />} onClick={() => setRaiding(true)}>
          {t("live:raid.action")}
        </Button>
      )}
      <Button
        variant={onAir ? "danger" : "secondary"}
        icon={onAir ? <Square className="fill-current" /> : undefined}
        onClick={() => setEnding(true)}
      >
        {onAir ? t("stream.end") : t("stream.cancel")}
      </Button>
      <ConfirmDialog
        open={ending}
        onClose={() => setEnding(false)}
        title={onAir ? t("stream.end") : t("stream.cancel")}
        description={onAir ? t("stream.endConfirm") : t("stream.cancelConfirm")}
        confirmLabel={onAir ? t("stream.end") : t("stream.cancel")}
        loading={end.isPending}
        onConfirm={() => end.mutate()}
      />
      <RaidDialog streamId={streamId} open={raiding} onClose={() => setRaiding(false)} />
    </div>
  );
}

/**
 * How the stream gets its picture: from this app (camera or screen, WHIP),
 * or from OBS or another encoder with the stream key. Switching while the
 * app is sending is refused: the broadcast would just stop.
 */
function Broadcast({ streamId }: { streamId: string }) {
  const { t } = useTranslation("studio");
  const [method, setMethod] = useState<"app" | "encoder">("encoder");
  const [publishing, setPublishing] = useState(false);
  const methods = [
    { value: "app", label: t("publish.app") },
    { value: "encoder", label: t("live:control.method.encoder") },
  ] as const;
  return (
    <section className="flex flex-col gap-3 rounded-card bg-surface p-4" data-testid="broadcast">
      <header>
        <h2 className="font-black">{t("live:control.methodTitle")}</h2>
        <p className="mt-1 text-sm text-ink-soft">{t("publish.methodLead")}</p>
      </header>
      <fieldset className="flex gap-2" aria-label={t("live:control.methodTitle")}>
        {methods.map((option) => (
          <button
            key={option.value}
            type="button"
            aria-pressed={method === option.value}
            onClick={() => {
              if (publishing) return void toast.message(t("live:publish.stopFirst"));
              setMethod(option.value);
            }}
            className={cn(
              "h-9 rounded-full border-2 px-3.5 text-sm font-black",
              method === option.value
                ? "border-ink bg-sun text-[#17122b]"
                : "border-line text-ink-soft hover:text-ink",
            )}
          >
            {option.label}
          </button>
        ))}
      </fieldset>
      {method === "app" ? (
        <PublishPanel streamId={streamId} onPublishingChange={setPublishing} />
      ) : (
        <IngestPanel streamId={streamId} />
      )}
    </section>
  );
}
