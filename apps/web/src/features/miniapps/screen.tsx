import { useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { common } from "@tokuly/api";
import {
  admit,
  cardMessage,
  HAND_OVER_TIMEOUT_MS,
  miniAppHref,
  miniAppKeys,
  opening,
  personOf,
  QUIET_AFTER_NO_MS,
  requestSignIn,
} from "@tokuly/core/miniapps";
import { answer, type Call, type Card, refuse, type Scope } from "@tokuly/miniapp/protocol";
import { ArrowLeft, Flag, MoreHorizontal, RotateCw, ShieldOff } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { LogoMark } from "#/components/ui/logo";
import { Menu } from "#/components/ui/menu";
import { EmojiText } from "#/features/emoji";
import { ReportDialog } from "#/features/engagement";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { useMe, useSessionStatus } from "#/stores/session";
import {
  conversationName,
  type dev,
  messageClient,
  miniAppClient,
  NS,
  useConversation,
  useMiniApp,
} from "./api";
import { listenToFrame, reply } from "./bridge";
import { AppIcon } from "./parts";
import { ConsentSheet, FriendsSheet, ShareSheet } from "./sheets";

/** What the page reads from its address (`miniAppHref`). */
export interface MiniAppSearch {
  /** A card's path on the mini app's origin. */
  p?: string;
  /** The conversation it was opened from. */
  c?: string;
  /** The approved origin, which the page's policy lets it frame. */
  o?: string;
}

/** A call that waits for the person. */
type Waiting =
  | { id: string; kind: "consent"; scope: Scope; call: Call }
  | { id: string; kind: "friends"; max: number }
  /** `clientId` is the message's, made once: a retry after a lost answer posts it once. */
  | { id: string; kind: "share"; card: Card; clientId: string };

/**
 * `/miniapps/<id>`: runs an approved mini app in a sandboxed frame, with
 * Tokuly's bar above it, and answers its bridge calls (`docs/miniapps.md`).
 */
export function MiniAppScreen({ appId, search }: { appId: string; search: MiniAppSearch }) {
  const { t } = useTranslation(NS);
  const status = useSessionStatus();
  const query = useMiniApp(status === "signedIn" ? appId : "");

  if (status === "unknown" || (status === "signedIn" && query.isPending))
    return (
      <div className="grid h-dvh place-items-center bg-bg">
        <LogoMark className="size-20 animate-float" />
      </div>
    );
  if (status === "signedOut")
    return (
      <Problem title={t("signIn.title")} body={t("signIn.body")}>
        <Link
          to="/login"
          search={{ redirect: miniAppHref(appId, { path: search.p, conversationId: search.c }) }}
          className="pressable sticker inline-flex h-12 items-center justify-center rounded-full bg-brand px-6 font-black text-on-brand"
        >
          {t("signIn.login")}
        </Link>
      </Problem>
    );
  const miniApp = query.data?.miniApp;
  if (!miniApp)
    return (
      <Problem
        title={t("unavailable.title")}
        body={errorMessage(query.error, { namespace: NS })}
        back={search.c}
      />
    );
  return (
    <Frame
      miniApp={miniApp}
      granted={query.data?.grantedScopes ?? []}
      search={search}
      key={miniApp.launchUrl}
    />
  );
}

function Frame({
  miniApp,
  granted,
  search,
}: {
  miniApp: dev.MiniApp;
  granted: string[];
  search: MiniAppSearch;
}) {
  const { t, i18n } = useTranslation(NS);
  const queryClient = useQueryClient();
  const me = useMe();
  const frame = useRef<HTMLIFrameElement>(null);
  const [waiting, setWaiting] = useState<Waiting | null>(null);
  /** The call waiting now, for work that finishes later: it answers only that one. */
  const pending = useRef<string | null>(null);
  /** A sheet's hand-over is on its way: the sheet cannot be closed under it. */
  const [busy, setBusy] = useState(false);
  const [reloads, setReloads] = useState(0);
  const [reporting, setReporting] = useState(false);
  const quietUntil = useRef(0);
  const conversationId = search.c ?? "";
  // Where a card goes; one the person cannot see is no conversation at all.
  const conversation = useConversation(conversationId);
  const back = conversationId ? `/chat/${conversationId}` : "/chat";
  // The address names the origin the page's policy allows; the frame shows
  // only what the API approved. When they differ, the address is corrected.
  const misnamed = search.o !== miniApp.origin;
  useEffect(() => {
    if (misnamed)
      window.location.replace(
        miniAppHref(miniApp.appId, { path: search.p, conversationId, origin: miniApp.origin }),
      );
  }, [misnamed, miniApp.appId, miniApp.origin, search.p, conversationId]);

  const requested = miniApp.scopes.map((scope) => scope.scope);
  const { src, launch } = opening({
    launchUrl: miniApp.launchUrl,
    cardPath: search.p,
    language: i18n.language,
    inConversation: Boolean(conversationId) && !conversation.isError,
    requested,
    granted,
  });

  const send = (response: Parameters<typeof reply>[1]) => {
    if (frame.current) reply(frame.current, response);
  };

  /**
   * The people handed to the mini app, as the server gives them out: the
   * mini app's own ID for each, never Tokuly's ID or handle.
   */
  const handOver = async (id: string, userIds: string[], single: boolean) => {
    try {
      const { people } = await miniAppClient().getMiniAppPeople({ appId: miniApp.appId, userIds });
      const persons = people.map(personOf);
      send(answer(id, single ? persons[0] : persons));
    } catch (error) {
      toast.error(errorMessage(error, { namespace: NS }));
      send(refuse(id, "UNAVAILABLE", "the people could not be handed over"));
    }
  };

  /** A one-time code for the mini app's server, posted to its approved origin only (`reply`). */
  const signIn = async (id: string, codeChallenge: string) => {
    const result = await requestSignIn(
      (request) => miniAppClient().startMiniAppSignIn(request),
      miniApp.appId,
      codeChallenge,
    );
    send(
      "code" in result
        ? answer(id, { code: result.code })
        : refuse(id, result.error, result.message),
    );
  };

  /** Runs a call whose scope (if any) is granted. */
  const run = (id: string, call: Call) => {
    switch (call.method) {
      case "hello":
        return send(answer(id, launch));
      case "getProfile":
        return me?.user
          ? void handOver(id, [me.user.id], true)
          : send(refuse(id, "UNAVAILABLE", "not signed in"));
      case "pickFriends":
        return wait({ id, kind: "friends", max: call.max });
      case "shareCard":
        return wait({ id, kind: "share", card: call.card, clientId: crypto.randomUUID() });
      case "requestSignIn":
        return void signIn(id, call.codeChallenge);
      case "close":
        send(answer(id, { closed: true }));
        window.location.assign(back);
    }
  };

  const onCall = (id: string, call: Call) => {
    const step = admit(call, {
      requested,
      granted,
      inConversation: launch.inConversation,
      waiting: waiting !== null,
      quietUntil: quietUntil.current,
      now: Date.now(),
    });
    if (step.kind === "refuse") return send(refuse(id, step.code, step.message));
    if (step.kind === "ask") return wait({ id, kind: "consent", scope: step.scope, call });
    run(id, call);
  };
  const latest = useRef(onCall);
  useEffect(() => {
    latest.current = onCall;
  });
  // A reload is a new frame element to listen to.
  useEffect(() => {
    const element = frame.current;
    if (!element || misnamed || reloads < 0) return;
    return listenToFrame(element, (id, call) => latest.current(id, call));
  }, [misnamed, reloads]);

  function wait(next: Waiting) {
    pending.current = next.id;
    setWaiting(next);
  }

  const settle = () => {
    pending.current = null;
    setWaiting(null);
  };

  /** Runs a hand-over; the sheet stays until it is done. */
  const handing = async (work: () => Promise<void>) => {
    setBusy(true);
    try {
      await work();
    } finally {
      setBusy(false);
    }
  };

  const grant = async () => {
    if (waiting?.kind !== "consent") return;
    const { id, call } = waiting;
    try {
      // OAuth-style: everything the approved manifest asks for, agreed to once.
      const response = await miniAppClient().grantMiniApp(
        { appId: miniApp.appId, scopes: requested },
        { timeoutMs: HAND_OVER_TIMEOUT_MS },
      );
      queryClient.setQueryData(miniAppKeys.app(miniApp.appId), {
        miniApp,
        grantedScopes: response.grantedScopes,
      });
      if (pending.current !== id) return;
      settle();
      run(id, call);
    } catch (error) {
      toast.error(errorMessage(error, { namespace: NS }));
    }
  };

  const shareCard = async () => {
    if (waiting?.kind !== "share") return;
    const { id, card, clientId } = waiting;
    try {
      await messageClient().sendMessage(
        {
          conversationId,
          clientId,
          text: cardMessage(card, window.location.origin, miniApp.appId),
        },
        { timeoutMs: HAND_OVER_TIMEOUT_MS },
      );
      if (pending.current !== id) return;
      send(answer(id, { shared: true }));
      settle();
      toast.success(t("share.done"));
    } catch (error) {
      toast.error(errorMessage(error, { namespace: NS }));
    }
  };

  const cancel = (code: "CONSENT_DENIED" | "CANCELLED") => {
    // A "no" while a "yes" is on its way would answer twice.
    if (busy) return;
    if (waiting) send(refuse(waiting.id, code, "the person said no"));
    quietUntil.current = Date.now() + QUIET_AFTER_NO_MS;
    settle();
  };

  const revoke = async () => {
    try {
      await miniAppClient().revokeMiniAppGrant({ appId: miniApp.appId });
      await queryClient.invalidateQueries({ queryKey: miniAppKeys.app(miniApp.appId) });
      toast.success(t("menu.revoked"));
    } catch (error) {
      toast.error(errorMessage(error, { namespace: NS }));
    }
  };

  return (
    <div className="flex h-dvh flex-col bg-bg sm:items-center sm:justify-center sm:p-6">
      <div className="flex min-h-0 w-full flex-1 flex-col sm:sticker-lg sm:max-h-[52rem] sm:max-w-md sm:overflow-hidden sm:rounded-[2rem]">
        <header className="flex items-center gap-2 border-b-2 border-line bg-surface px-2 py-2">
          <a
            href={back}
            aria-label={t("back")}
            className="grid size-10 shrink-0 place-items-center rounded-full hover:bg-surface-2"
          >
            <ArrowLeft className="size-5" />
          </a>
          <AppIcon icon={miniApp.icon} name={miniApp.name} className="size-8 rounded-lg" />
          <div className="min-w-0 flex-1 leading-tight">
            <p className="truncate font-black">
              <EmojiText text={miniApp.name} />
            </p>
            <p className="truncate text-[11px] font-bold text-ink-faint">
              {t("byline", { handle: miniApp.developer?.handle ?? "" })}
            </p>
          </div>
          <Menu
            trigger={
              <Button variant="ghost" size="sm" aria-label={t("menu.open")}>
                <MoreHorizontal className="size-5" />
              </Button>
            }
            actions={[
              {
                label: t("menu.reload"),
                icon: <RotateCw className="size-4" />,
                onSelect: () => setReloads(reloads + 1),
              },
              {
                label: t("menu.revoke"),
                icon: <ShieldOff className="size-4" />,
                danger: true,
                disabled: launch.grantedScopes.length === 0,
                onSelect: () => void revoke(),
              },
              {
                label: t("menu.report"),
                icon: <Flag className="size-4" />,
                danger: true,
                onSelect: () => setReporting(true),
              },
            ]}
          />
        </header>
        {misnamed ? (
          <div className="grid flex-1 place-items-center">
            <LogoMark className="size-16 animate-float" />
          </div>
        ) : (
          <iframe
            key={reloads}
            ref={frame}
            src={src}
            title={miniApp.name}
            // Scripts and forms only: an opaque origin (no cookies or storage of
            // this site), no top navigation, no pop-ups, no dialogs.
            sandbox="allow-scripts allow-forms"
            allow=""
            // The SDK learns which Tokuly framed it from the referrer's origin.
            referrerPolicy="origin"
            className="min-h-0 w-full flex-1 border-0 bg-white"
            data-testid="mini-app-frame"
          />
        )}
      </div>

      <ReportDialog
        subject={{ type: common.SubjectType.APP, id: miniApp.appId }}
        open={reporting}
        onOpenChange={setReporting}
        label={miniApp.name}
      />
      <ConsentSheet
        open={waiting?.kind === "consent"}
        miniApp={miniApp}
        busy={busy}
        onAllow={() => void handing(grant)}
        onDeny={() => cancel("CONSENT_DENIED")}
      />
      <FriendsSheet
        open={waiting?.kind === "friends"}
        miniAppName={miniApp.name}
        max={waiting?.kind === "friends" ? waiting.max : 1}
        onPick={(friends: common.UserSummary[]) => {
          if (waiting)
            void handOver(
              waiting.id,
              friends.map((friend) => friend.id),
              false,
            );
          settle();
        }}
        onCancel={() => cancel("CANCELLED")}
      />
      <ShareSheet
        open={waiting?.kind === "share"}
        miniApp={miniApp}
        card={waiting?.kind === "share" ? waiting.card : undefined}
        to={conversationName(conversation.data, me?.user?.id)}
        busy={busy}
        onShare={() => void handing(shareCard)}
        onCancel={() => cancel("CANCELLED")}
      />
    </div>
  );
}

function Problem({
  title,
  body,
  back,
  children,
}: {
  title: string;
  body: string;
  back?: string;
  children?: ReactNode;
}) {
  const { t } = useTranslation(NS);
  return (
    <div className="grid h-dvh place-items-center bg-bg px-6">
      <div className="flex max-w-sm flex-col items-center gap-3 text-center">
        <LogoMark className="size-16" />
        <h1 className="text-xl font-black">{title}</h1>
        <p className="text-sm leading-relaxed text-ink-soft">{body}</p>
        {children ?? (
          <a
            href={back ? `/chat/${back}` : "/chat"}
            className="pressable sticker inline-flex h-11 items-center rounded-full bg-surface px-5 font-black"
          >
            {t("back")}
          </a>
        )}
      </div>
    </div>
  );
}
