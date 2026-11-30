import { Code, ConnectError } from "@connectrpc/connect";
import { describe, expect, it } from "vitest";
import {
  admit,
  cardMessage,
  miniAppHref,
  miniAppLinkAlone,
  miniAppMessage,
  nextStep,
  opening,
  personOf,
  QUIET_AFTER_NO_MS,
  readMiniAppLink,
  requestSignIn,
} from "./model";

const ID = "0193b7a2-1c2d-7e3f-8a9b-0c1d2e3f4a5b";
const WEB = "https://tokuly.app";

describe("mini app addresses", () => {
  it("builds the page address with what it opens with", () => {
    expect(miniAppHref(ID)).toBe(`/miniapps/${ID}`);
    expect(
      miniAppHref(ID, {
        path: "/?total=3600",
        conversationId: "c1",
        origin: "https://warikan.example",
      }),
    ).toBe(`/miniapps/${ID}?p=%2F%3Ftotal%3D3600&c=c1&o=https%3A%2F%2Fwarikan.example`);
  });

  it("reads links to mini apps on this site only", () => {
    expect(readMiniAppLink(`${WEB}/miniapps/${ID}?p=%2F%3Ftotal%3D3600`, WEB)).toEqual({
      appId: ID,
      path: "/?total=3600",
    });
    expect(readMiniAppLink(`/miniapps/${ID.toUpperCase()}`, WEB)).toEqual({ appId: ID, path: "" });
    for (const href of [
      `https://evil.example/miniapps/${ID}`,
      `${WEB}/miniapps/not-an-id`,
      `${WEB}/miniapps/${ID}/more`,
      `${WEB}/developers/apps/${ID}`,
      "javascript:alert(1)",
    ])
      expect(readMiniAppLink(href, WEB), href).toBeUndefined();
  });

  it("turns a card into a message ending in its link", () => {
    expect(
      cardMessage(
        { title: "割り勘", text: "1人 ¥1,200", path: "/?total=3600" },
        `${WEB}/chat/x`,
        ID,
      ),
    ).toBe(`割り勘\n1人 ¥1,200\n${WEB}/miniapps/${ID}?p=%2F%3Ftotal%3D3600`);
    expect(cardMessage({ title: "日程", text: "", path: "/" }, WEB, ID)).toBe(
      `日程\n${WEB}/miniapps/${ID}`,
    );
  });

  it("sends a mini app itself as its link alone, which every client draws as its card", () => {
    const message = miniAppMessage(ID, `${WEB}/chat/x`);
    expect(message).toBe(`${WEB}/miniapps/${ID}`);
    expect(readMiniAppLink(message, WEB)).toEqual({ appId: ID, path: "" });
  });

  it("knows a message that is nothing but a mini app's link", () => {
    expect(miniAppLinkAlone(` ${WEB}/miniapps/${ID}\n`, WEB)).toEqual({ appId: ID, path: "" });
    expect(miniAppLinkAlone(`割り勘\n${WEB}/miniapps/${ID}`, WEB)).toBeUndefined();
    expect(miniAppLinkAlone(`${WEB}/miniapps/${ID} みて`, WEB)).toBeUndefined();
    expect(miniAppLinkAlone("https://elsewhere.example/miniapps/x", WEB)).toBeUndefined();
    expect(miniAppLinkAlone("", WEB)).toBeUndefined();
  });
});

describe("nextStep", () => {
  const state = { requested: ["profile"], granted: [] as string[], inConversation: true };

  it("asks once for a requested scope, then runs", () => {
    expect(nextStep({ method: "getProfile" }, state)).toEqual({ kind: "ask", scope: "profile" });
    expect(nextStep({ method: "getProfile" }, { ...state, granted: ["profile"] })).toEqual({
      kind: "run",
    });
  });

  it("refuses scopes the manifest never asked for, whatever was granted", () => {
    expect(
      nextStep({ method: "pickFriends", max: 3 }, { ...state, granted: ["friends"] }),
    ).toMatchObject({
      kind: "refuse",
      code: "SCOPE_NOT_REQUESTED",
    });
  });

  it("shares only into a conversation", () => {
    const share = { method: "shareCard" as const, card: { title: "t", text: "", path: "/" } };
    expect(nextStep(share, state)).toEqual({ kind: "run" });
    expect(nextStep(share, { ...state, inConversation: false })).toMatchObject({
      code: "NOT_IN_CONVERSATION",
    });
  });
});

describe("personOf", () => {
  it("hands over the mini app's own ID, a name and a picture, nothing else", () => {
    const person = personOf({
      $typeName: "tokuly.dev.v1.MiniAppPerson",
      userId: "0193b7a2-1c2d-7e3f-8a9b-0c1d2e3f4a5b",
      appUserId: "k3x9AbQ2fT1mZ8pLw0sYvA",
      name: "ゆい",
      avatarUrl: "",
    });
    expect(person).toEqual({ id: "k3x9AbQ2fT1mZ8pLw0sYvA", name: "ゆい", avatarUrl: "" });
  });
});

describe("admit", () => {
  const state = {
    requested: ["profile", "friends"],
    granted: ["profile"],
    inConversation: true,
    waiting: false,
    quietUntil: 0,
    now: 10_000,
  };
  const share = { method: "shareCard" as const, card: { title: "t", text: "", path: "/" } };

  it("asks one question at a time; hello is always answered", () => {
    expect(admit({ method: "getProfile" }, { ...state, waiting: true })).toMatchObject({
      code: "BUSY",
    });
    expect(admit({ method: "hello" }, { ...state, waiting: true })).toEqual({ kind: "run" });
  });

  it("opens no sheet for a moment after a no, but answers what needs none", () => {
    const quiet = { ...state, quietUntil: state.now + QUIET_AFTER_NO_MS };
    for (const call of [{ method: "pickFriends" as const, max: 3 }, share])
      expect(admit(call, quiet), call.method).toMatchObject({ code: "BUSY" });
    expect(admit({ method: "getProfile" }, { ...quiet, granted: [] })).toMatchObject({
      code: "BUSY",
    });
    expect(admit({ method: "getProfile" }, quiet)).toEqual({ kind: "run" });
    expect(admit(share, { ...state, quietUntil: state.now })).toEqual({ kind: "run" });
  });

  it("keeps the refusals of nextStep", () => {
    expect(admit(share, { ...state, inConversation: false })).toMatchObject({
      code: "NOT_IN_CONVERSATION",
    });
  });
});

describe("opening", () => {
  const base = {
    launchUrl: "https://warikan.example/app/",
    cardPath: undefined,
    language: "ja-JP",
    inConversation: true,
    requested: ["profile"],
    granted: ["profile", "friends"],
  };

  it("loads the launch URL and hands over the granted scopes still asked for", () => {
    expect(opening(base)).toEqual({
      src: "https://warikan.example/app/",
      launch: { path: "/app/", language: "ja", inConversation: true, grantedScopes: ["profile"] },
    });
  });

  it("loads a card's page on the approved origin only", () => {
    expect(opening({ ...base, cardPath: "/?total=3600", language: "en" })).toMatchObject({
      src: "https://warikan.example/?total=3600",
      launch: { path: "/?total=3600", language: "en" },
    });
    expect(opening({ ...base, cardPath: "//evil.example/" }).src).toBe(base.launchUrl);
  });
});

describe("requestSignIn", () => {
  const refused = (reason: string) => async () => {
    throw new ConnectError("no", Code.FailedPrecondition, { "x-tokuly-error": reason });
  };

  it("hands back the server's code for the mini app and challenge asked", async () => {
    const asked: unknown[] = [];
    const answer = await requestSignIn(
      async (request) => {
        asked.push(request);
        return { code: "one-time" };
      },
      ID,
      "challenge",
    );
    expect(answer).toEqual({ code: "one-time" });
    expect(asked).toEqual([{ appId: ID, codeChallenge: "challenge" }]);
  });

  it("says why not in the bridge's words", async () => {
    for (const [reason, code] of [
      ["MINI_APP_SCOPE_NOT_GRANTED", "CONSENT_DENIED"],
      ["CODE_CHALLENGE_INVALID", "INVALID_REQUEST"],
      ["MINI_APP_NOT_FOUND", "UNAVAILABLE"],
    ] as const)
      expect(await requestSignIn(refused(reason), ID, "c"), reason).toMatchObject({ error: code });
  });
});
