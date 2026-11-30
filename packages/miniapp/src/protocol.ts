/**
 * The messages between a mini app and Tokuly (`docs/miniapps.md`).
 *
 * A mini app sends a request (`{ protocol, id, call }`); Tokuly answers it
 * once (`{ protocol, id, ok, result | error }`). Both sides read what they
 * receive through the schemas below (valibot) and drop anything else: a
 * message that is not shaped like the protocol is not an error, it is
 * somebody else's. A schema keeps only the fields it names.
 *
 * Platform-neutral: the hosts (web, mobile) and the SDK all use it.
 */

import * as v from "valibot";

export const PROTOCOL = "tokuly.miniapp.v1";

/**
 * What a mini app may be granted: `profile` (who the person is), `friends`
 * (friends they pick), `account` (its server may recognise them: `requestSignIn`).
 */
export type Scope = "profile" | "friends" | "account";

export const SCOPES: readonly Scope[] = ["profile", "friends", "account"];

/** A person as a mini app sees them: never Tokuly's user ID or handle. */
export interface Person {
  /** Theirs for this mini app only: stable for it, different in every other mini app. */
  id: string;
  /** Their display name. */
  name: string;
  /** Empty for a minor and for people without a picture. */
  avatarUrl: string;
}

/** What a mini app learns when it starts. */
export interface Launch {
  /** The path the mini app was opened at (a card's `path`, or the launch URL's). */
  path: string;
  language: "ja" | "en";
  /** Whether a card can be shared: the mini app was opened from a conversation. */
  inConversation: boolean;
  grantedScopes: Scope[];
}

/** What each call resolves to. */
export interface Results {
  hello: Launch;
  getProfile: Person;
  pickFriends: Person[];
  shareCard: { shared: true };
  close: { closed: true };
  /**
   * A one-time code for the mini app's server: it redeems it at Tokuly's
   * token endpoint with the PKCE verifier and its client secret, within 60
   * seconds, once, and learns the person's `id` for this mini app.
   */
  requestSignIn: { code: string };
}

export type ErrorCode =
  /** The message is a request but breaks a rule (a field, a limit). */
  | "INVALID_REQUEST"
  | "UNKNOWN_METHOD"
  /** The approved manifest does not ask for the scope this call needs. */
  | "SCOPE_NOT_REQUESTED"
  /** The person did not grant the scope. */
  | "CONSENT_DENIED"
  /** The person closed the picker or the share sheet. */
  | "CANCELLED"
  /** `shareCard` outside a conversation. */
  | "NOT_IN_CONVERSATION"
  /** Another call is waiting for the person. */
  | "BUSY"
  | "UNAVAILABLE";

export interface BridgeError {
  code: ErrorCode;
  message: string;
}

export const LIMITS = {
  titleChars: 60,
  textChars: 200,
  pathChars: 500,
  idChars: 64,
  /** Friends one `pickFriends` may return. */
  friends: 20,
} as const;

// Control characters (other than a line break in a card's text).
// biome-ignore lint/suspicious/noControlCharactersInRegex: that is what it finds
const CONTROL = /[\u0000-\u0009\u000b-\u001f\u007f]/;

/** Limits count characters (code points), not UTF-16 units. */
const chars = (text: string) => [...text].length;

const TITLE_RULE = `card.title must be 1-${LIMITS.titleChars} characters on one line`;
const TEXT_RULE = `card.text must be at most ${LIMITS.textChars} characters`;
const PATH_RULE = "card.path must be a path on the mini app's origin";
const MAX_RULE = `max must be 1-${LIMITS.friends}`;
const CHALLENGE_RULE =
  "codeChallenge must be BASE64URL(SHA256(code_verifier)) without padding (RFC 7636 S256)";

/** A path on the mini app's own origin: `/…`, never `//host`, a scheme or a backslash. */
const CardPathSchema = v.pipe(
  v.string(PATH_RULE),
  v.maxLength(LIMITS.pathChars, PATH_RULE),
  v.startsWith("/", PATH_RULE),
  v.check(
    (path) => !path.startsWith("//") && !path.includes("\\") && !CONTROL.test(path),
    PATH_RULE,
  ),
);

/**
 * A card shared to the conversation the mini app was opened from: a title of
 * 1-60 characters on one line, up to 200 characters of text, and the path on
 * the mini app's origin the card opens (`/`, `/?total=1200`; `/` when left out).
 */
const CardSchema = v.object(
  {
    title: v.pipe(
      v.string(TITLE_RULE),
      v.trim(),
      v.check(
        (title) =>
          chars(title) >= 1 &&
          chars(title) <= LIMITS.titleChars &&
          !CONTROL.test(title) &&
          !title.includes("\n"),
        TITLE_RULE,
      ),
    ),
    text: v.optional(
      v.pipe(
        v.string(TEXT_RULE),
        v.trim(),
        v.check((text) => chars(text) <= LIMITS.textChars && !CONTROL.test(text), TEXT_RULE),
      ),
      "",
    ),
    path: v.optional(CardPathSchema, "/"),
  },
  "card is missing",
);

export type Card = v.InferOutput<typeof CardSchema>;

const CallSchema = v.variant("method", [
  v.object({ method: v.literal("hello") }),
  v.object({ method: v.literal("getProfile") }),
  v.object({
    method: v.literal("pickFriends"),
    max: v.nullish(
      v.pipe(
        v.number(MAX_RULE),
        v.integer(MAX_RULE),
        v.minValue(1, MAX_RULE),
        v.maxValue(LIMITS.friends, MAX_RULE),
      ),
      LIMITS.friends,
    ),
  }),
  v.object({ method: v.literal("shareCard"), card: CardSchema }),
  v.object({ method: v.literal("close") }),
  v.object({
    method: v.literal("requestSignIn"),
    codeChallenge: v.pipe(v.string(CHALLENGE_RULE), v.regex(/^[A-Za-z0-9_-]{43}$/, CHALLENGE_RULE)),
  }),
]);

export type Call = v.InferOutput<typeof CallSchema>;

export type Method = Call["method"];

const METHODS: ReadonlySet<string> = new Set(
  CallSchema.options.map((option) => option.entries.method.literal),
);

/** A request of this protocol, its call still unread: what decides whether it is answered at all. */
const RequestSchema = v.object({
  protocol: v.literal(PROTOCOL),
  id: v.pipe(v.string(), v.minLength(1), v.maxLength(LIMITS.idChars)),
  call: v.unknown(),
});

const ResponseSchema = v.variant("ok", [
  v.object({
    protocol: v.literal(PROTOCOL),
    id: v.string(),
    ok: v.literal(true),
    result: v.optional(v.unknown()),
  }),
  v.object({
    protocol: v.literal(PROTOCOL),
    id: v.string(),
    ok: v.literal(false),
    // A code this SDK does not know yet still answers the call.
    error: v.object({
      code: v.pipe(
        v.string(),
        v.transform((code) => code as ErrorCode),
      ),
      message: v.fallback(v.string(), ""),
    }),
  }),
]);

export type Request = { protocol: typeof PROTOCOL; id: string; call: Call };

export type Response =
  | { protocol: typeof PROTOCOL; id: string; ok: true; result: unknown }
  | { protocol: typeof PROTOCOL; id: string; ok: false; error: BridgeError };

/** The scope a call needs, if any. */
export function scopeOf(call: Call): Scope | undefined {
  if (call.method === "getProfile") return "profile";
  if (call.method === "pickFriends") return "friends";
  if (call.method === "requestSignIn") return "account";
  return undefined;
}

/**
 * Reads what a host received. `undefined` when it is not a request of this
 * protocol (ignore it); `{ error }` for a request that breaks a rule (answer
 * it with the error when it has an `id`).
 */
export function readRequest(
  data: unknown,
): { id: string; call: Call } | { id: string; error: BridgeError } | undefined {
  const request = v.safeParse(RequestSchema, data);
  if (!request.success) return undefined;
  const { id, call } = request.output;
  const method = v.safeParse(v.object({ method: v.string() }), call);
  if (!method.success) return invalid(id, "call.method is missing");
  if (!METHODS.has(method.output.method))
    return {
      id,
      error: { code: "UNKNOWN_METHOD", message: `unknown method ${method.output.method}` },
    };
  const read = v.safeParse(CallSchema, call);
  return read.success
    ? { id, call: read.output }
    : invalid(id, read.issues[0]?.message ?? "invalid call");
}

const invalid = (id: string, message: string) => ({
  id,
  error: { code: "INVALID_REQUEST" as const, message },
});

/** A path on the mini app's own origin: `/…`, never `//host` or a scheme. */
export function isCardPath(path: unknown): path is string {
  return v.is(CardPathSchema, path);
}

/**
 * The page a card opens: its path on the launch URL's origin. `undefined`
 * when the path would leave that origin.
 */
export function cardTarget(launchUrl: string, path: string): string | undefined {
  if (!isCardPath(path)) return undefined;
  try {
    const launch = new URL(launchUrl);
    const target = new URL(path, launch.origin);
    return target.origin === launch.origin ? target.href : undefined;
  } catch {
    return undefined;
  }
}

/** Reads what the SDK received: an answer of this protocol, or `undefined`. */
export function readResponse(data: unknown): Response | undefined {
  const read = v.safeParse(ResponseSchema, data);
  return read.success ? (read.output as Response) : undefined;
}
export const answer = (id: string, result: unknown): Response => ({
  protocol: PROTOCOL,
  id,
  ok: true,
  result,
});

export const refuse = (id: string, code: ErrorCode, message: string): Response => ({
  protocol: PROTOCOL,
  id,
  ok: false,
  error: { code, message },
});
