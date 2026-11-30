import { useQueryClient } from "@tanstack/react-query";
import type { SessionState, video } from "@tokuly/api";
import { liveKeys } from "@tokuly/core/live";
import { rereadOnWelcome } from "@tokuly/core/query";
import { videoKeys } from "@tokuly/core/video/keys";
import { Layers, LogOut, Radio, ShieldCheck } from "lucide-react";
import { useEffect, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "#/components/button";
import { followOwnStreams } from "#/features/chat/room";
import { ModerationView } from "#/features/moderation/moderation-view";
import { OverlaysView } from "#/features/overlays/overlays-view";
import { ServerScreen } from "#/features/server/server-screen";
import { SignInScreen } from "#/features/session/sign-in-screen";
import { CreateStreamDialog } from "#/features/streams/create-dialog";
import { useMyChannels } from "#/features/streams/queries";
import { NoChannel, StreamList } from "#/features/streams/stream-list";
import { StreamView } from "#/features/streams/stream-view";
import { api } from "#/lib/api";
import { cn } from "#/lib/cn";
import { SERVER_URL } from "#/lib/config";
import { realtime } from "#/lib/realtime";

/** The session as it is now; the app shows sign-in, the studio, or nothing yet. */
function useSession(): SessionState {
  return useSyncExternalStore(
    (listener) => api.session.subscribe(listener),
    () => api.session.state,
  );
}

export function App() {
  return SERVER_URL ? <OnServer /> : <ServerScreen />;
}

function OnServer() {
  const session = useSession();
  const [changingServer, setChangingServer] = useState(false);
  if (session.status === "unknown") return <div className="h-full" data-testid="starting" />;
  if (session.status === "signedOut")
    return changingServer ? (
      <ServerScreen onBack={() => setChangingServer(false)} />
    ) : (
      <SignInScreen onChangeServer={() => setChangingServer(true)} />
    );
  return <Studio name={session.me.user?.displayName ?? ""} />;
}

function Studio({ name }: { name: string }) {
  const { t } = useTranslation("studio");
  const queryClient = useQueryClient();
  const channels = useMyChannels();
  const [channelId, setChannelId] = useState("");
  const [streamId, setStreamId] = useState("");
  const [creating, setCreating] = useState(false);
  const [view, setView] = useState<"streams" | "overlays" | "moderation">("streams");

  useEffect(() => {
    const offOwn = followOwnStreams(queryClient);
    // Lists and stream pages read before the user's stream was in place may lack a push.
    const offWelcome = rereadOnWelcome(queryClient, realtime, [
      liveKeys.lists,
      liveKeys.streams,
      videoKeys.myChannels,
    ]);
    realtime.start();
    return () => {
      offOwn();
      offWelcome();
      realtime.stop();
    };
  }, [queryClient]);

  const list = channels.data ?? [];
  const channel: video.Channel | undefined =
    list.find((candidate) => candidate.summary?.id === channelId) ?? list[0];
  return (
    <div className="flex h-full flex-col">
      <header className="flex h-14 shrink-0 items-center gap-3 border-b-2 border-line bg-surface px-4">
        <span className="grid size-8 place-items-center rounded-xl bg-brand text-on-brand">
          <Radio className="size-4" />
        </span>
        <span className="font-black">{t("appName")}</span>
        <nav className="ml-2 flex gap-1" aria-label={t("views.label")}>
          {(
            [
              ["streams", <Radio key="streams" />, t("streams.title")],
              ["overlays", <Layers key="overlays" />, t("live:overlays.title")],
              ["moderation", <ShieldCheck key="moderation" />, t("live:moderation.title")],
            ] as const
          ).map(([name, icon, label]) => (
            <button
              key={name}
              type="button"
              aria-current={view === name ? "page" : undefined}
              onClick={() => setView(name)}
              className={cn(
                "flex h-9 items-center gap-1.5 rounded-full px-3.5 text-sm font-black [&>svg]:size-4",
                view === name ? "bg-brand-soft text-ink" : "text-ink-soft hover:bg-surface-2",
              )}
            >
              {icon}
              {label}
            </button>
          ))}
        </nav>
        {list.length > 1 && (
          <select
            aria-label={t("live:studio.channelPicker")}
            className="h-9 rounded-full border-2 border-line bg-surface px-3 text-sm font-bold"
            value={channel?.summary?.id ?? ""}
            onChange={(event) => {
              setChannelId(event.target.value);
              setStreamId("");
            }}
          >
            {list.map((candidate) => (
              <option key={candidate.summary?.id} value={candidate.summary?.id}>
                {candidate.summary?.name}
              </option>
            ))}
          </select>
        )}
        <span className="flex-1" />
        <span className="text-sm font-bold text-ink-soft">{t("account.signedInAs", { name })}</span>
        <Button
          variant="ghost"
          size="sm"
          icon={<LogOut />}
          onClick={async () => {
            await api.session.signOut();
            // Everything held for the account goes with the page.
            window.location.reload();
          }}
        >
          {t("account.signOut")}
        </Button>
      </header>
      {channels.isPending ? null : !channel?.summary ? (
        <NoChannel />
      ) : view === "overlays" ? (
        <OverlaysView key={channel.summary.id} channelId={channel.summary.id} />
      ) : view === "moderation" ? (
        <ModerationView key={channel.summary.id} channelId={channel.summary.id} />
      ) : (
        <div className="flex min-h-0 flex-1">
          <aside className="flex w-72 shrink-0 flex-col border-r-2 border-line p-3">
            <StreamList
              channel={channel}
              selectedId={streamId}
              onSelect={setStreamId}
              onCreate={() => setCreating(true)}
            />
          </aside>
          <main className="min-w-0 flex-1">
            {streamId ? (
              <StreamView streamId={streamId} />
            ) : (
              <div className="grid h-full place-items-center p-6 text-center">
                <div>
                  <p className="text-5xl" aria-hidden>
                    🎙️
                  </p>
                  <h1 className="mt-3 text-xl font-black">{t("streams.pick")}</h1>
                  <p className="mt-2 text-sm text-ink-soft">{t("streams.pickLead")}</p>
                </div>
              </div>
            )}
          </main>
          <CreateStreamDialog
            channelId={channel.summary.id}
            open={creating}
            onClose={() => setCreating(false)}
            onCreated={setStreamId}
          />
        </div>
      )}
    </div>
  );
}
