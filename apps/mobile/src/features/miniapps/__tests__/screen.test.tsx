import { Code, ConnectError } from "@connectrpc/connect";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { chat, create } from "@tokuly/api";
import * as dev from "@tokuly/api/gen/tokuly/dev/v1/dev_pb.js";
import { HAND_OVER_TIMEOUT_MS } from "@tokuly/core/miniapps";
import { type Call, PROTOCOL } from "@tokuly/miniapp/protocol";
import { Alert, Platform } from "react-native";
import { SafeAreaProvider } from "react-native-safe-area-context";
import { useSessionStore } from "#/features/session/store";
import { api } from "#/lib/api";
import { SERVER_URL } from "#/lib/config";
import { testQueryClient } from "#/testing/query";
import { MiniAppScreen } from "../screen";

jest.mock("#/lib/api", () => ({ api: jest.fn(), apiWith: jest.fn(), authClient: jest.fn() }));
jest.mock("expo-router", () => ({ router: { push: jest.fn(), back: jest.fn() } }));
/** Each new ID one higher, from …0001 in every test. */
let mockUuids = 0;
jest.mock("expo-crypto", () => ({
  randomUUID: () => `0193b7a2-0000-7000-8000-${String(++mockUuids).padStart(12, "0")}`,
}));
jest.mock("#/platform/web-data", () => ({ clearWebData: jest.fn(async () => {}) }));

/** The web view, at the edge: the props it was given and the scripts run in its page. */
const mockWeb = { props: {} as Record<string, unknown>, scripts: [] as string[] };
jest.mock("react-native-webview", () => {
  const React = jest.requireActual("react");
  const { View } = jest.requireActual("react-native");
  return {
    WebView: React.forwardRef((props: Record<string, unknown>, ref: unknown) => {
      mockWeb.props = props;
      React.useImperativeHandle(ref, () => ({
        injectJavaScript: (script: string) => mockWeb.scripts.push(script),
        goBack: () => {},
        stopLoading: () => {},
      }));
      return React.createElement(View, { testID: props.testID });
    }),
  };
});

const ORIGIN = "https://warikan.example";
const ME = { id: "me", handle: "me", displayName: "わたし" };
const YUI = { id: "yui", handle: "yui", displayName: "ゆい" };
const KID = { id: "kid", handle: "kid", displayName: "こども" };

const MINI_APP = create(dev.MiniAppSchema, {
  appId: "0193b7a2-1c2d-7e3f-8a9b-0c1d2e3f4a5b",
  name: "割り勘",
  launchUrl: `${ORIGIN}/`,
  origin: ORIGIN,
  scopes: [
    { scope: "profile", description: { ja: "あなたの表示名とアイコン", en: "Your name" } },
    { scope: "friends", description: { ja: "えらんだ友達の表示名とアイコン", en: "Friends" } },
  ],
  developer: { handle: "dev" },
});

/** The API of the account in use, and every request it was sent. */
type Sent = { method: string; request: unknown }[];

/** `overrides` replaces methods of the API, given the requests sent so far. */
function signIn({
  granted = [] as string[],
  overrides = (_sent: Sent): Record<string, (request: never) => Promise<unknown>> => ({}),
} = {}) {
  const sent: Sent = [];
  const record =
    <T,>(method: string, result: (request: never) => T) =>
    async (request: never) => {
      sent.push({ method, request });
      return result(request);
    };
  const service = {
    getMiniApp: async () => ({ miniApp: MINI_APP, grantedScopes: granted }),
    grantMiniApp: record("grantMiniApp", () => ({ grantedScopes: ["profile", "friends"] })),
    getMiniAppPeople: record("getMiniAppPeople", (request: { userIds: string[] }) => ({
      people: request.userIds.map((id) => ({
        userId: id,
        appUserId: `app-${id}`,
        name: id,
        avatarUrl: "",
      })),
    })),
    checkMiniAppFriends: async () => ({ unshareableUserIds: [KID.id] }),
    listFriends: async () => ({ friends: [{ user: YUI }, { user: KID }] }),
    getConversation: async () => ({
      conversation: create(chat.ConversationSchema, {
        id: "c1",
        kind: chat.ConversationKind.DIRECT,
        members: [ME, YUI],
      }),
    }),
    sendMessage: record("sendMessage", () => ({})),
    ...overrides(sent),
  };
  jest.mocked(api).mockReturnValue({ service: () => service } as never);
  useSessionStore.setState({
    state: { status: "signedIn", sessionId: "s1", me: { user: ME } } as never,
  });
  return sent;
}

/** The mini app says something from its main frame (or from `url`, another frame). */
async function ask(id: string, call: Call, { url = `${ORIGIN}/`, isTopFrame = true } = {}) {
  const onMessage = mockWeb.props.onMessage as (event: unknown) => void;
  await act(async () =>
    onMessage({
      nativeEvent: { url, isTopFrame, data: JSON.stringify({ protocol: PROTOCOL, id, call }) },
    }),
  );
}

/** What the page heard: the answers the scripts hand it. */
function answers(): { id: string; ok: boolean; result?: unknown; error?: { code: string } }[] {
  const heard: never[] = [];
  for (const script of mockWeb.scripts)
    new Function("window", "MessageEvent", script)(
      {
        location: { origin: ORIGIN },
        dispatchEvent: (event: { data: never }) => heard.push(event.data),
      },
      class {
        data: unknown;
        constructor(_type: string, init: { data: unknown }) {
          this.data = init.data;
        }
      },
    );
  return heard;
}
const answerTo = (id: string) => answers().find((response) => response.id === id);

async function open(conversationId = "c1") {
  await render(
    <SafeAreaProvider
      initialMetrics={{
        frame: { x: 0, y: 0, width: 320, height: 640 },
        insets: { top: 0, left: 0, right: 0, bottom: 0 },
      }}
    >
      <QueryClientProvider client={testQueryClient()}>
        <MiniAppScreen appId={MINI_APP.appId} path="/?total=3600" conversationId={conversationId} />
      </QueryClientProvider>
    </SafeAreaProvider>,
  );
  await screen.findByTestId("mini-app-view");
}

async function withPlatform<T>(os: string, version: string, action: () => Promise<T>) {
  const originalOS = Object.getOwnPropertyDescriptor(Platform, "OS");
  const originalVersion = Object.getOwnPropertyDescriptor(Platform, "Version");
  Object.defineProperty(Platform, "OS", { configurable: true, value: os });
  Object.defineProperty(Platform, "Version", { configurable: true, value: version });
  try {
    return await action();
  } finally {
    if (originalOS) Object.defineProperty(Platform, "OS", originalOS);
    if (originalVersion) Object.defineProperty(Platform, "Version", originalVersion);
  }
}

/** A button that hands something over works once its sheet has been in front for a moment. */
async function pressArmed(testID: string) {
  const button = screen.getByTestId(testID);
  expect(button).toBeDisabled();
  await waitFor(() => expect(screen.getByTestId(testID)).toBeEnabled(), { timeout: 2000 });
  await act(() => fireEvent.press(screen.getByTestId(testID)));
}

beforeEach(() => {
  mockUuids = 0;
  mockWeb.props = {};
  mockWeb.scripts = [];
});

describe("MiniAppScreen", () => {
  it("loads only the approved origin, with nothing of the app in the web view", async () => {
    signIn();
    await open();
    const props = mockWeb.props;
    expect(props.source).toEqual({ uri: `${ORIGIN}/?total=3600` });
    expect(props).toMatchObject({
      incognito: true,
      sharedCookiesEnabled: false,
      thirdPartyCookiesEnabled: false,
      setSupportMultipleWindows: false,
      allowFileAccess: false,
      allowFileAccessFromFileURLs: false,
      allowUniversalAccessFromFileURLs: false,
      geolocationEnabled: false,
      mediaCapturePermissionGrantType: "deny",
      pinnedOrigin: ORIGIN,
      refuseUnansweredLoads: true,
    });
    // Downloads are the app's to handle, and it handles none.
    expect(props.onFileDownload).toEqual(expect.any(Function));
    expect(props.injectedJavaScript).toBeUndefined();
    expect(props.injectedJavaScriptBeforeContentLoaded).toContain("User denied Geolocation");
    expect(props.injectedJavaScriptBeforeContentLoadedForMainFrameOnly).toBe(false);
    expect(props.injectedJavaScriptObject).toBeUndefined();
    const mayStart = props.onShouldStartLoadWithRequest as (request: object) => boolean;
    expect(mayStart({ url: `${ORIGIN}/next`, isTopFrame: true })).toBe(true);
    expect(mayStart({ url: "https://evil.example/", isTopFrame: true })).toBe(false);
    expect(mayStart({ url: "tokuly://wallet", isTopFrame: true })).toBe(false);
  });

  it("uses the JS shim in the iOS 26 development E2E build", async () => {
    const previous = process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY;
    process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY = "1";
    try {
      await withPlatform("ios", "26.2", async () => {
        signIn();
        await open();
        expect(mockWeb.props.injectedJavaScriptBeforeContentLoaded).toContain(
          "User denied Geolocation",
        );
        expect(screen.getByTestId("mini-app-geolocation-e2e-mode")).toHaveTextContent(
          "JS shim geolocation denial E2E",
        );
      });
    } finally {
      if (previous === undefined) delete process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY;
      else process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY = previous;
    }
  });

  it("omits the shim only on iOS 27+ in the development native-delegate E2E build", async () => {
    const previous = process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY;
    process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY = "1";
    try {
      await withPlatform("ios", "27.2", async () => {
        signIn();
        await open();
        expect(mockWeb.props.geolocationEnabled).toBe(false);
        expect(mockWeb.props.injectedJavaScriptBeforeContentLoaded).toBeUndefined();
        expect(screen.getByTestId("mini-app-geolocation-e2e-mode")).toHaveTextContent(
          "Native geolocation denial E2E",
        );
      });
    } finally {
      if (previous === undefined) delete process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY;
      else process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY = previous;
    }
  });

  it("keeps the JS shim on Android when the native-delegate flag is set", async () => {
    const previous = process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY;
    process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY = "1";
    try {
      await withPlatform("android", "35", async () => {
        signIn();
        await open();
        expect(mockWeb.props.injectedJavaScriptBeforeContentLoaded).toContain(
          "User denied Geolocation",
        );
        expect(screen.queryByTestId("mini-app-geolocation-e2e-mode")).toBeNull();
      });
    } finally {
      if (previous === undefined) delete process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY;
      else process.env.EXPO_PUBLIC_E2E_NATIVE_GEO_DENY = previous;
    }
  });

  it("takes the page down as soon as it is seen elsewhere, while it is still loading", async () => {
    signIn();
    await open();
    const progress = mockWeb.props.onLoadProgress as (event: unknown) => void;
    await act(async () =>
      progress({ nativeEvent: { url: `${ORIGIN}/next`, canGoBack: true, progress: 0.3 } }),
    );
    expect(screen.queryByTestId("mini-app-left")).toBeNull();
    await act(async () =>
      progress({ nativeEvent: { url: "https://evil.example/", canGoBack: true, progress: 0.1 } }),
    );
    expect(screen.getByTestId("mini-app-left")).toBeTruthy();
    expect(screen.queryByTestId("mini-app-view")).toBeNull();
  });

  it("answers hello with where it opened; nothing from other frames is answered", async () => {
    signIn({ granted: ["profile"] });
    await open();
    await ask("1", { method: "hello" });
    expect(answerTo("1")).toMatchObject({
      ok: true,
      result: {
        path: "/?total=3600",
        language: "ja",
        inConversation: true,
        grantedScopes: ["profile"],
      },
    });
    await ask("2", { method: "getProfile" }, { isTopFrame: false });
    await ask("3", { method: "getProfile" }, { url: "https://ads.example/" });
    expect(answerTo("2")).toBeUndefined();
    expect(answerTo("3")).toBeUndefined();
  });

  it("asks once for the manifest's scopes, then hands over the mini app's own ID", async () => {
    const sent = signIn();
    await open();
    await ask("1", { method: "getProfile" });
    expect(await screen.findByText("「割り勘」に許可する?")).toBeOnTheScreen();
    expect(screen.getByText("あなたの表示名とアイコン")).toBeOnTheScreen();
    await pressArmed("mini-app-allow");
    await waitFor(() => expect(answerTo("1")).toBeDefined());
    expect(sent).toEqual([
      {
        method: "grantMiniApp",
        request: { appId: MINI_APP.appId, scopes: ["profile", "friends"] },
      },
      { method: "getMiniAppPeople", request: { appId: MINI_APP.appId, userIds: ["me"] } },
    ]);
    expect(answerTo("1")?.result).toEqual({ id: "app-me", name: "me", avatarUrl: "" });
  });

  it("after a no, keeps sheets away for a moment", async () => {
    signIn();
    await open();
    await ask("1", { method: "getProfile" });
    await act(() => fireEvent.press(screen.getByTestId("mini-app-deny")));
    expect(answerTo("1")?.error?.code).toBe("CONSENT_DENIED");
    await ask("2", { method: "pickFriends", max: 3 });
    expect(answerTo("2")?.error?.code).toBe("BUSY");
  });

  it("offers friends who may be handed over, and hands over only those picked", async () => {
    const sent = signIn({ granted: ["profile", "friends"] });
    await open();
    await ask("1", { method: "pickFriends", max: 3 });
    expect(await screen.findByText("この友達はミニアプリにわたせないよ")).toBeOnTheScreen();
    expect(screen.getByTestId("mini-app-friend-kid")).toBeDisabled();
    await act(() => fireEvent.press(screen.getByTestId("mini-app-friend-yui")));
    await pressArmed("mini-app-give");
    await waitFor(() => expect(answerTo("1")).toBeDefined());
    expect(sent).toEqual([
      { method: "getMiniAppPeople", request: { appId: MINI_APP.appId, userIds: ["yui"] } },
    ]);
    expect(answerTo("1")?.result).toEqual([{ id: "app-yui", name: "yui", avatarUrl: "" }]);
  });

  it("shares a card into the named conversation as the person's message", async () => {
    const sent = signIn({ granted: ["profile", "friends"] });
    await open();
    const card = { title: "割り勘: ¥3,600 を2人で", text: "1人 ¥1,800", path: "/?total=3600&n=2" };
    await ask("1", { method: "shareCard", card });
    expect(
      await screen.findByText("「割り勘」がこのカードを「ゆい」に送ろうとしています。"),
    ).toBeOnTheScreen();
    expect(screen.getByText(card.title)).toBeOnTheScreen();
    await pressArmed("mini-app-send");
    await waitFor(() =>
      expect(answerTo("1")).toMatchObject({ ok: true, result: { shared: true } }),
    );
    expect(sent).toEqual([
      {
        method: "sendMessage",
        request: {
          conversationId: "c1",
          clientId: "0193b7a2-0000-7000-8000-000000000001",
          text: `${card.title}\n${card.text}\n${SERVER_URL}/miniapps/${MINI_APP.appId}?p=%2F%3Ftotal%3D3600%26n%3D2`,
        },
      },
    ]);
  });

  it("keeps a sheet up while its yes is on its way, and answers that yes once", async () => {
    let grantArrives = () => {};
    signIn({
      overrides: () => ({
        grantMiniApp: async () => {
          await new Promise<void>((resolve) => {
            grantArrives = resolve;
          });
          return { grantedScopes: ["profile", "friends"] };
        },
      }),
    });
    await open();
    await ask("1", { method: "getProfile" });
    await screen.findByTestId("mini-app-consent");
    await pressArmed("mini-app-allow");
    // A tap outside, or "not now", while the grant is on its way: the sheet stays.
    await act(() => fireEvent.press(screen.getByTestId("mini-app-consent-backdrop")));
    expect(screen.getByTestId("mini-app-deny")).toBeDisabled();
    await act(() => fireEvent.press(screen.getByTestId("mini-app-deny")));
    expect(answerTo("1")).toBeUndefined();
    expect(screen.getByTestId("mini-app-consent")).toBeOnTheScreen();

    await act(async () => grantArrives());
    await waitFor(() => expect(answerTo("1")).toBeDefined());
    expect(answers()).toEqual([
      expect.objectContaining({
        id: "1",
        ok: true,
        result: expect.objectContaining({ id: "app-me" }),
      }),
    ]);
  });

  it("lets the sheet go when its yes never arrives: the grant has a time limit", async () => {
    const alert = jest.spyOn(Alert, "alert").mockImplementation(() => {});
    const limits: (number | undefined)[] = [];
    signIn({
      overrides: () => ({
        grantMiniApp: async (_request: never, options?: { timeoutMs?: number }) => {
          limits.push(options?.timeoutMs);
          // What the transport does once the time limit has passed.
          throw new ConnectError("the grant took too long", Code.DeadlineExceeded);
        },
      }),
    });
    await open();
    await ask("1", { method: "getProfile" });
    await screen.findByTestId("mini-app-consent");
    await pressArmed("mini-app-allow");
    await waitFor(() => expect(alert).toHaveBeenCalled());
    expect(limits).toEqual([HAND_OVER_TIMEOUT_MS]);
    // Not stuck: "not now" works again, and the mini app hears it.
    await waitFor(() => expect(screen.getByTestId("mini-app-deny")).toBeEnabled());
    await act(() => fireEvent.press(screen.getByTestId("mini-app-consent-backdrop")));
    await waitFor(() => expect(answerTo("1")?.error?.code).toBe("CONSENT_DENIED"));
    alert.mockRestore();
  });

  it("sends a card again under the same message ID after a lost answer: it posts once", async () => {
    const alert = jest.spyOn(Alert, "alert").mockImplementation(() => {});
    let tries = 0;
    const sent = signIn({
      granted: ["profile", "friends"],
      overrides: (sent) => ({
        sendMessage: async (request: never, options?: { timeoutMs?: number }) => {
          sent.push({ method: "sendMessage", request });
          expect(options?.timeoutMs).toBe(HAND_OVER_TIMEOUT_MS);
          tries += 1;
          // The server took the first one; only its answer got lost.
          if (tries === 1) throw new Error("network lost");
          return {};
        },
      }),
    });
    await open();
    await ask("1", { method: "shareCard", card: { title: "割り勘", text: "", path: "/" } });
    await screen.findByText("「割り勘」がこのカードを「ゆい」に送ろうとしています。");
    await pressArmed("mini-app-send");
    await waitFor(() => expect(alert).toHaveBeenCalled());
    expect(answerTo("1")).toBeUndefined();
    await act(() => fireEvent.press(screen.getByTestId("mini-app-send")));
    await waitFor(() => expect(answerTo("1")).toMatchObject({ ok: true }));
    const ids = sent.map(({ request }) => (request as { clientId: string }).clientId);
    expect(ids).toEqual([ids[0], ids[0]]);
    alert.mockRestore();
  });

  it("shares nothing when it was not opened from a conversation", async () => {
    signIn();
    await open("");
    await ask("1", { method: "shareCard", card: { title: "t", text: "", path: "/" } });
    expect(answerTo("1")?.error?.code).toBe("NOT_IN_CONVERSATION");
  });
});
