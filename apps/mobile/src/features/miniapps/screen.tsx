import { useQueryClient } from "@tanstack/react-query";
import { common, engagement } from "@tokuly/api";
import {
  admit,
  cardMessage,
  HAND_OVER_TIMEOUT_MS,
  miniAppKeys,
  opening,
  personOf,
  QUIET_AFTER_NO_MS,
} from "@tokuly/core/miniapps";
import {
  answer,
  type Call,
  type Card,
  type Response,
  refuse,
  type Scope,
} from "@tokuly/miniapp/protocol";
import { randomUUID } from "expo-crypto";
import { router } from "expo-router";
import { ChevronLeft, MoreHorizontal } from "lucide-react-native";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ActivityIndicator,
  Alert,
  BackHandler,
  Platform,
  Pressable,
  Text,
  View,
} from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { WebView, type WebViewMessageEvent, type WebViewNavigation } from "react-native-webview";
import { ActionSheet } from "#/components/action-sheet";
import { Button } from "#/components/button";
import { titleOf } from "#/features/chat/text";
import { useMe } from "#/features/session/store";
import { webScreenOpened } from "#/features/web/open-screens";
import { api } from "#/lib/api";
import { SERVER_URL } from "#/lib/config";
import { errorMessage } from "#/lib/errors";
import i18n from "#/lib/i18n";
import { useTheme } from "#/lib/theme";
import { clearWebData } from "#/platform/web-data";
import { type dev, messageClient, miniAppClient, useMiniApp, useShareTarget } from "./api";
import { mayLoad, readBridgeMessage, replyScript } from "./bridge";
import { AppIcon } from "./parts";
import { ConsentSheet, FriendsSheet, ShareSheet } from "./sheets";

/** iOS before 27 has no WKWebView geolocation permission delegate. */
const denyMiniAppGeolocation = `(() => {
  const error = Object.freeze({ code: 1, message: "User denied Geolocation" });
  const schedule = globalThis.setTimeout.bind(globalThis);
  const reportDenied = (onError) => {
    if (typeof onError === "function") schedule(() => onError(error), 0);
  };
  const geolocation = Object.freeze({
    getCurrentPosition(_onSuccess, onError) { reportDenied(onError); },
    watchPosition(_onSuccess, onError) { reportDenied(onError); return 0; },
    clearWatch() {},
  });
  const targets = [];
  if (typeof Navigator !== "undefined") targets.push(Navigator.prototype);
  if (typeof navigator !== "undefined") targets.push(navigator);
  for (const target of targets) {
    try {
      Object.defineProperty(target, "geolocation", {
        configurable: false,
        enumerable: true,
        value: geolocation,
        writable: false,
      });
    } catch {}
  }
})();
true;`;

function geolocationE2EConfig() {
  const requested = __DEV__ && process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY === "1";
  const nativeOnly =
    requested && Platform.OS === "ios" && Number.parseInt(String(Platform.Version), 10) >= 27;
  return {
    nativeOnly,
    mode:
      requested && Platform.OS === "ios"
        ? nativeOnly
          ? "Native geolocation denial E2E"
          : "JS shim geolocation denial E2E"
        : undefined,
  };
}

/** The web view without extra props (`WebView<undefined>` is `never` to TypeScript 7). */
const MiniAppWebView = WebView<object>;

/** A call that waits for the person. */
type Waiting =
  | { id: string; kind: "consent"; scope: Scope; call: Call }
  | { id: string; kind: "friends"; max: number }
  /** `clientId` is the message's, made once: a retry after a lost answer posts it once. */
  | { id: string; kind: "share"; card: Card; clientId: string };

const REPORT_CATEGORIES = [
  ["SPAM", engagement.ReportCategory.SPAM],
  ["IMPERSONATION", engagement.ReportCategory.IMPERSONATION],
  ["SEXUAL", engagement.ReportCategory.SEXUAL],
  ["ILLEGAL", engagement.ReportCategory.ILLEGAL],
  ["OTHER", engagement.ReportCategory.OTHER],
] as const;

/**
 * `/miniapps/<id>`: an approved mini app in a web view under Tokuly's bar,
 * answering its bridge calls (`docs/miniapps.md`). `path` is a card's page on
 * its origin; `conversationId` the conversation it was opened from, where a
 * card goes.
 */
export function MiniAppScreen({
  appId,
  path,
  conversationId,
}: {
  appId: string;
  path?: string;
  conversationId?: string;
}) {
  const { t } = useTranslation("mobile");
  const { colors } = useTheme();
  const query = useMiniApp(appId);
  const miniApp = query.data?.miniApp;
  if (query.isPending)
    return (
      <SafeAreaView className="flex-1 items-center justify-center bg-bg">
        <ActivityIndicator color={colors.brand} />
      </SafeAreaView>
    );
  if (!miniApp)
    return (
      <SafeAreaView
        testID="mini-app-unavailable"
        className="flex-1 items-center justify-center gap-3 bg-bg px-6"
      >
        <Text className="text-lg font-black text-ink">{t("miniApps.unavailable")}</Text>
        <Text className="text-center text-sm text-ink-soft">{errorMessage(query.error)}</Text>
        <Button variant="secondary" onPress={() => router.back()}>
          {t("miniApps.back")}
        </Button>
      </SafeAreaView>
    );
  return (
    <Host
      key={`${miniApp.appId} ${miniApp.launchUrl}`}
      miniApp={miniApp}
      granted={query.data?.grantedScopes ?? []}
      path={path}
      conversationId={conversationId ?? ""}
    />
  );
}

/**
 * The web view and its bridge. What keeps the mini app to itself:
 * - it loads only its approved origin (`mayLoad`; `originWhitelist` lets
 *   every request reach that check, since what it refuses itself it hands to
 *   other apps; Android decides it natively, `pinnedOrigin`), and anything
 *   that still lands elsewhere is taken down;
 * - only its main frame on that origin is answered (`readBridgeMessage`),
 *   and answers reach only that frame (`replyScript`);
 * - nothing of the app is in it: no injected script or object, no tokens,
 *   no cookies of the app's own (incognito, no third-party cookies), no
 *   files or downloads, no camera, microphone or location, no new windows;
 * - the web views' data is emptied before it opens and after the last web
 *   view closes, as for web screens: another account's mini apps never see
 *   what this one's stored.
 */
function Host({
  miniApp,
  granted,
  path,
  conversationId,
}: {
  miniApp: dev.MiniApp;
  granted: string[];
  path: string | undefined;
  conversationId: string;
}) {
  const geolocationE2E = geolocationE2EConfig();
  const { t } = useTranslation("mobile");
  const { colors } = useTheme();
  const queryClient = useQueryClient();
  const me = useMe();
  const web = useRef<WebView<object>>(null);
  const canGoBack = useRef(false);
  const quietUntil = useRef(0);
  const [cleared, setCleared] = useState(false);
  const [left, setLeft] = useState(false);
  const [reloads, setReloads] = useState(0);
  const [menu, setMenu] = useState(false);
  const [reporting, setReporting] = useState(false);
  const [waiting, setWaiting] = useState<Waiting | null>(null);
  /** The call waiting now, for work that finishes later: it answers only that one. */
  const pending = useRef<string | null>(null);
  /** A sheet's hand-over is on its way: the sheet cannot be closed under it. */
  const [busy, setBusy] = useState(false);
  const target = useShareTarget(conversationId);
  const origin = miniApp.origin;
  const requested = miniApp.scopes.map((scope) => scope.scope);
  const { src, launch } = opening({
    launchUrl: miniApp.launchUrl,
    cardPath: path,
    language: i18n.language,
    inConversation: Boolean(conversationId) && !target.isError,
    requested,
    granted,
  });

  // Nothing an earlier web view stored is there when this one loads; closing
  // it leaves nothing behind once no other web view is open.
  useEffect(() => {
    let current = true;
    void clearWebData().then(() => current && setCleared(true));
    const closed = webScreenOpened();
    return () => {
      current = false;
      closed();
    };
  }, []);

  // Android's back button goes back in the mini app first.
  useEffect(() => {
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      if (!canGoBack.current) return false;
      web.current?.goBack();
      return true;
    });
    return () => subscription.remove();
  }, []);

  const send = (response: Response) => web.current?.injectJavaScript(replyScript(response, origin));

  /**
   * The people handed to the mini app, as the server gives them out: the
   * mini app's own ID for each, never Tokuly's ID or handle.
   */
  const handOver = async (id: string, userIds: string[], single: boolean) => {
    const client = miniAppClient();
    try {
      const { people } = await client.getMiniAppPeople({ appId: miniApp.appId, userIds });
      const persons = people.map(personOf);
      send(answer(id, single ? persons[0] : persons));
    } catch (error) {
      Alert.alert(errorMessage(error));
      send(refuse(id, "UNAVAILABLE", "the people could not be handed over"));
    }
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
        return wait({ id, kind: "share", card: call.card, clientId: randomUUID() });
      case "close":
        send(answer(id, { closed: true }));
        router.back();
    }
  };

  const onMessage = ({ nativeEvent }: WebViewMessageEvent) => {
    const read = readBridgeMessage(nativeEvent, origin);
    if (!read) return;
    if ("error" in read) return send(refuse(read.id, read.error.code, read.error.message));
    const { id, call } = read;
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

  const cancel = (code: "CONSENT_DENIED" | "CANCELLED") => {
    // A "no" while a "yes" is on its way would answer twice.
    if (busy) return;
    if (waiting) send(refuse(waiting.id, code, "the person said no"));
    quietUntil.current = Date.now() + QUIET_AFTER_NO_MS;
    settle();
  };

  const grant = async () => {
    if (waiting?.kind !== "consent") return;
    const { id, call } = waiting;
    const client = miniAppClient();
    try {
      // Everything the approved manifest asks for, agreed to once.
      const response = await client.grantMiniApp(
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
      Alert.alert(errorMessage(error));
    }
  };

  const pick = async (friends: common.UserSummary[]) => {
    if (waiting?.kind !== "friends") return;
    settle();
    await handOver(
      waiting.id,
      friends.map((friend) => friend.id),
      false,
    );
  };

  const share = async () => {
    if (waiting?.kind !== "share") return;
    const { id, card, clientId } = waiting;
    const messages = messageClient();
    try {
      await messages.sendMessage(
        { conversationId, clientId, text: cardMessage(card, SERVER_URL, miniApp.appId) },
        { timeoutMs: HAND_OVER_TIMEOUT_MS },
      );
      if (pending.current !== id) return;
      send(answer(id, { shared: true }));
      settle();
    } catch (error) {
      Alert.alert(errorMessage(error));
    }
  };

  const revoke = async () => {
    try {
      await miniAppClient().revokeMiniAppGrant({ appId: miniApp.appId });
      await queryClient.invalidateQueries({ queryKey: miniAppKeys.app(miniApp.appId) });
      Alert.alert(t("miniApps.menu.revoked"));
    } catch (error) {
      Alert.alert(errorMessage(error));
    }
  };

  const report = async (category: engagement.ReportCategory) => {
    const reports = api().service(engagement.ReportService);
    try {
      await reports.createReport({
        subject: { type: common.SubjectType.APP, id: miniApp.appId },
        category,
        text: "",
      });
      Alert.alert(t("miniApps.report.sent"));
    } catch (error) {
      Alert.alert(errorMessage(error));
    }
  };

  // Whatever took the page off its origin (a redirect or a form a platform
  // did not ask about, a question Android stopped waiting for after 250 ms,
  // a frame iOS mistook), it is not shown, and no answer goes there. Progress
  // too: iOS reports a start only for what it took for the main frame, and a
  // page that never finishes loading would never report the end.
  const onNavigation = (state: Pick<WebViewNavigation, "url" | "canGoBack">) => {
    canGoBack.current = state.canGoBack;
    if (state.url && state.url !== "about:blank" && !mayLoad({ url: state.url }, origin)) {
      web.current?.stopLoading();
      setLeft(true);
    }
  };

  return (
    <SafeAreaView edges={["top", "bottom"]} className="flex-1 bg-bg" testID="mini-app-screen">
      <View className="flex-row items-center gap-2 border-b border-line bg-surface px-2 py-2">
        <Pressable
          testID="mini-app-back"
          accessibilityRole="button"
          accessibilityLabel={t("miniApps.back")}
          onPress={() => router.back()}
          className="p-1"
        >
          <ChevronLeft size={26} color={colors.ink} />
        </Pressable>
        <AppIcon icon={miniApp.icon} name={miniApp.name} size={32} />
        <View className="min-w-0 flex-1">
          <Text numberOfLines={1} className="font-black text-ink">
            {miniApp.name}
          </Text>
          <Text numberOfLines={1} className="text-[11px] font-bold text-ink-faint">
            {t("miniApps.byline", { handle: miniApp.developer?.handle ?? "" })}
          </Text>
        </View>
        <Pressable
          testID="mini-app-menu"
          accessibilityRole="button"
          accessibilityLabel={t("miniApps.menu.open")}
          onPress={() => setMenu(true)}
          className="p-2"
        >
          <MoreHorizontal size={22} color={colors.ink} />
        </Pressable>
      </View>

      {geolocationE2E.mode && (
        <Text
          testID="mini-app-geolocation-e2e-mode"
          className="bg-yellow-100 px-2 py-1 text-center text-xs font-bold text-black"
        >
          {geolocationE2E.mode}
        </Text>
      )}

      {left ? (
        <View className="flex-1 items-center justify-center gap-3 px-6" testID="mini-app-left">
          <Text className="text-center font-black text-ink">{t("miniApps.left")}</Text>
          <Button
            variant="secondary"
            onPress={() => {
              setLeft(false);
              setReloads(reloads + 1);
            }}
          >
            {t("miniApps.menu.reload")}
          </Button>
        </View>
      ) : !cleared ? (
        <View className="flex-1 items-center justify-center">
          <ActivityIndicator color={colors.brand} />
        </View>
      ) : (
        <MiniAppWebView
          key={reloads}
          ref={web}
          testID="mini-app-view"
          source={{ uri: src }}
          originWhitelist={["*"]}
          onShouldStartLoadWithRequest={(request) => mayLoad(request, origin)}
          // Android (the patch): the same rule, decided natively, so a redirect
          // within the origin never waits for JS; for a URL without a host,
          // which it leaves to JS, an answer later than 250 ms is a refusal
          // (the library would allow the load).
          pinnedOrigin={origin}
          refuseUnansweredLoads
          onNavigationStateChange={onNavigation}
          onLoadProgress={({ nativeEvent }) => onNavigation(nativeEvent)}
          onMessage={onMessage}
          injectedJavaScriptBeforeContentLoaded={
            geolocationE2E.nativeOnly ? undefined : denyMiniAppGeolocation
          }
          injectedJavaScriptBeforeContentLoadedForMainFrameOnly={false}
          incognito
          sharedCookiesEnabled={false}
          thirdPartyCookiesEnabled={false}
          cacheEnabled={false}
          setSupportMultipleWindows={false}
          javaScriptCanOpenWindowsAutomatically={false}
          allowFileAccess={false}
          allowFileAccessFromFileURLs={false}
          allowUniversalAccessFromFileURLs={false}
          allowsLinkPreview={false}
          geolocationEnabled={false}
          mediaCapturePermissionGrantType="deny"
          // Nothing is saved to the device, and no request leaves with the
          // site's cookies (the patch makes this hold on Android).
          onFileDownload={() => {}}
          mixedContentMode="never"
          webviewDebuggingEnabled={__DEV__}
          onContentProcessDidTerminate={() => setReloads((n) => n + 1)}
          onRenderProcessGone={() => setReloads((n) => n + 1)}
          startInLoadingState
          renderLoading={() => (
            <View className="absolute inset-0 items-center justify-center bg-bg">
              <ActivityIndicator color={colors.brand} />
            </View>
          )}
          style={{ flex: 1, backgroundColor: "#ffffff" }}
        />
      )}

      <ActionSheet
        visible={menu}
        title={miniApp.name}
        onClose={() => setMenu(false)}
        actions={[
          {
            key: "mini-app-reload",
            label: t("miniApps.menu.reload"),
            onPress: () => {
              setLeft(false);
              setReloads(reloads + 1);
            },
          },
          ...(launch.grantedScopes.length > 0
            ? [
                {
                  key: "mini-app-revoke",
                  label: t("miniApps.menu.revoke"),
                  destructive: true,
                  onPress: () => void revoke(),
                },
              ]
            : []),
          {
            key: "mini-app-report",
            label: t("miniApps.menu.report"),
            destructive: true,
            onPress: () => setReporting(true),
          },
        ]}
      />
      <ActionSheet
        visible={reporting}
        title={t("miniApps.report.title")}
        onClose={() => setReporting(false)}
        actions={REPORT_CATEGORIES.map(([key, category]) => ({
          key: `mini-app-report-${key}`,
          label: t(`miniApps.report.categories.${key}`),
          onPress: () => void report(category),
        }))}
      />
      <ConsentSheet
        visible={waiting?.kind === "consent"}
        miniApp={miniApp}
        busy={busy}
        onAllow={() => void handing(grant)}
        onDeny={() => cancel("CONSENT_DENIED")}
      />
      <FriendsSheet
        visible={waiting?.kind === "friends"}
        miniAppName={miniApp.name}
        max={waiting?.kind === "friends" ? waiting.max : 1}
        onPick={pick}
        onCancel={() => cancel("CANCELLED")}
      />
      <ShareSheet
        visible={waiting?.kind === "share"}
        miniApp={miniApp}
        card={waiting?.kind === "share" ? waiting.card : undefined}
        to={target.data && me?.user ? titleOf(target.data, me.user.id) : ""}
        busy={busy}
        onShare={() => void handing(share)}
        onCancel={() => cancel("CANCELLED")}
      />
    </SafeAreaView>
  );
}
