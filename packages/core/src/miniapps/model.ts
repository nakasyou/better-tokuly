import { errorReason } from "@tokuly/api";
import type * as dev from "@tokuly/api/gen/tokuly/dev/v1/dev_pb.js";
import {
  type Call,
  type Card,
  cardTarget,
  type ErrorCode,
  type Launch,
  type Person,
  type Scope,
  scopeOf,
} from "@tokuly/miniapp/protocol";

/** Where a mini app opens inside Tokuly, and what it opens with. */
export interface MiniAppLink {
  appId: string;
  /** A card's path on the mini app's origin; empty for its launch URL. */
  path: string;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/**
 * The page that runs a mini app: `/miniapps/<id>`, with the card's path
 * (`p`), the conversation it was opened from (`c`) and the approved origin
 * (`o`), which the page's Content-Security-Policy allows as its only frame.
 */
export function miniAppHref(
  appId: string,
  {
    path = "",
    conversationId = "",
    origin = "",
  }: { path?: string; conversationId?: string; origin?: string } = {},
): string {
  const query = new URLSearchParams();
  if (path) query.set("p", path);
  if (conversationId) query.set("c", conversationId);
  if (origin) query.set("o", origin);
  const search = query.toString();
  return `/miniapps/${appId}${search ? `?${search}` : ""}`;
}

/**
 * Reads a link to a mini app in a message: `<webOrigin>/miniapps/<id>[?p=…]`
 * or the same path alone. Anything else (another site, another page) is not one.
 */
export function readMiniAppLink(href: string, webOrigin: string): MiniAppLink | undefined {
  let url: URL;
  try {
    url = new URL(href, webOrigin);
  } catch {
    return undefined;
  }
  if (url.origin !== new URL(webOrigin).origin) return undefined;
  const match = /^\/miniapps\/([^/]+)\/?$/.exec(url.pathname);
  const appId = match?.[1] ?? "";
  if (!UUID.test(appId)) return undefined;
  return { appId: appId.toLowerCase(), path: url.searchParams.get("p") ?? "" };
}

/** The message that sends a mini app itself (from the store or the chat's picker): its link alone. */
export function miniAppMessage(appId: string, webOrigin: string): string {
  return `${new URL(webOrigin).origin}${miniAppHref(appId)}`;
}

/**
 * The mini app a message is nothing but the link of (one sent from the store):
 * its card then stands for the whole message, with no address above it.
 */
export function miniAppLinkAlone(text: string, webOrigin: string): MiniAppLink | undefined {
  const trimmed = text.trim();
  if (!trimmed || /\s/.test(trimmed)) return undefined;
  return readMiniAppLink(trimmed, webOrigin);
}

/** The message a shared card becomes: its words, then the link that opens it. */
export function cardMessage(card: Card, webOrigin: string, appId: string): string {
  const link = `${new URL(webOrigin).origin}${miniAppHref(appId, { path: card.path === "/" ? "" : card.path })}`;
  return [card.title, card.text, link].filter(Boolean).join("\n");
}

/**
 * A person as the server hands them to a mini app (`GetMiniAppPeople`): the
 * mini app's own ID for them, never Tokuly's.
 */
export function personOf(person: dev.MiniAppPerson): Person {
  return { id: person.appUserId, name: person.name, avatarUrl: person.avatarUrl };
}

/** What a host does with a call before running it. */
export type Step =
  | { kind: "run" }
  /** Ask the person to grant this scope first (once per mini app). */
  | { kind: "ask"; scope: Scope }
  | { kind: "refuse"; code: ErrorCode; message: string };

/**
 * Decides whether a call may run: its scope must be one the approved manifest
 * asks for (`requested`) and one the person granted, and a card needs a
 * conversation to go to.
 */
export function nextStep(
  call: Call,
  {
    requested,
    granted,
    inConversation,
  }: { requested: string[]; granted: string[]; inConversation: boolean },
): Step {
  if (call.method === "shareCard" && !inConversation)
    return {
      kind: "refuse",
      code: "NOT_IN_CONVERSATION",
      message: "open the mini app from a conversation to share",
    };
  const scope = scopeOf(call);
  if (!scope) return { kind: "run" };
  if (!requested.includes(scope))
    return {
      kind: "refuse",
      code: "SCOPE_NOT_REQUESTED",
      message: `the manifest does not ask for ${scope}`,
    };
  return granted.includes(scope) ? { kind: "run" } : { kind: "ask", scope };
}

/** How long a mini app may not open another sheet after the person closed one. */
export const QUIET_AFTER_NO_MS = 3000;

/**
 * How long a sheet's hand-over (the grant, the card's message) may take. The
 * sheet cannot be closed while it runs, and a request that never answers
 * (a phone between networks; React Native's Android requests have no
 * timeout of their own) would keep it up for good, over Tokuly's bar.
 */
export const HAND_OVER_TIMEOUT_MS = 15_000;

/**
 * What a host does with a call that just arrived: `nextStep`, behind the two
 * rules of the sheets. One question to the person at a time (`BUSY` while
 * one is `waiting`), and after a "no" (`quietUntil`) no sheet for a moment:
 * a mini app that asks again at once would keep the person from Tokuly's
 * bar (back, report).
 */
export function admit(
  call: Call,
  {
    waiting,
    quietUntil,
    now,
    ...state
  }: Parameters<typeof nextStep>[1] & { waiting: boolean; quietUntil: number; now: number },
): Step {
  if (waiting && call.method !== "hello")
    return { kind: "refuse", code: "BUSY", message: "another call is waiting for the person" };
  const step = nextStep(call, state);
  if (step.kind === "refuse") return step;
  const asks = step.kind === "ask" || call.method === "pickFriends" || call.method === "shareCard";
  if (asks && now < quietUntil)
    return { kind: "refuse", code: "BUSY", message: "the person just said no; ask again later" };
  return step;
}

/**
 * What a host loads and tells the mini app at `hello`: the card's page on
 * the approved origin (`cardPath`), or the launch URL when there is none or
 * it would leave that origin; the scopes granted that the approved manifest
 * still asks for.
 */
export function opening({
  launchUrl,
  cardPath,
  language,
  inConversation,
  requested,
  granted,
}: {
  launchUrl: string;
  cardPath: string | undefined;
  language: string;
  inConversation: boolean;
  requested: string[];
  granted: string[];
}): { src: string; launch: Launch } {
  const src = (cardPath && cardTarget(launchUrl, cardPath)) || launchUrl;
  const url = new URL(src);
  return {
    src,
    launch: {
      path: url.pathname + url.search,
      language: language.startsWith("ja") ? "ja" : "en",
      inConversation,
      grantedScopes: granted.filter((scope): scope is Scope => requested.includes(scope)),
    },
  };
}

/** The bridge's answer to a `requestSignIn` the person may make: the server's one-time code, or why not. */
export type SignInAnswer = { code: string } | { error: ErrorCode; message: string };

/**
 * Asks the server for a mini app's sign-in code (`StartMiniAppSignIn`) and
 * says what the bridge answers: the code, or the reason in the bridge's
 * words. The code goes nowhere else: the host posts it to the mini app's
 * approved origin only.
 */
export async function requestSignIn(
  start: (request: { appId: string; codeChallenge: string }) => Promise<{ code: string }>,
  appId: string,
  codeChallenge: string,
): Promise<SignInAnswer> {
  try {
    const { code } = await start({ appId, codeChallenge });
    return { code };
  } catch (error) {
    switch (errorReason(error)) {
      case "MINI_APP_SCOPE_NOT_GRANTED":
        return { error: "CONSENT_DENIED", message: "the person has not granted account" };
      case "CODE_CHALLENGE_INVALID":
        return { error: "INVALID_REQUEST", message: "codeChallenge is not an S256 challenge" };
      default:
        return { error: "UNAVAILABLE", message: "no sign-in code could be made" };
    }
  }
}
