import * as v from "valibot";

/**
 * The rules of the text on a profile, as forms check them before saving:
 * the server's (identity `users.rs`), with its reasons as the messages, so a
 * form shows the same `errors` text for a value it refuses itself as for one
 * the server refuses. Lengths count graphemes after trimming, as the server
 * does; that is why these stay in code there and here, not in identity's
 * proto (#738 moved only rules that read the raw field).
 */

export const DISPLAY_NAME_MAX = 40;
export const BIO_MAX = 300;
export const SCHOOL_NAME_MAX = 60;

/** No control characters (a line break, a tab…): the server refuses them in one-line texts. */
const NO_CONTROLS = /^\P{Cc}*$/u;

export const displayNameRule = v.pipe(
  v.string(),
  v.trim(),
  v.minGraphemes(1, "DISPLAY_NAME_INVALID"),
  v.maxGraphemes(DISPLAY_NAME_MAX, "DISPLAY_NAME_INVALID"),
  v.regex(NO_CONTROLS, "DISPLAY_NAME_INVALID"),
);

/** 3–24 of a-z, 0-9, `_` and `-`, starting with a letter or a digit (lower case: forms lower it as it is typed). */
export const handleRule = v.pipe(
  v.string(),
  v.regex(/^[a-z0-9][a-z0-9_-]{2,23}$/, "HANDLE_INVALID"),
);

/** What a handle field keeps of what is typed: lower case, only the characters a handle has. */
export function handleInput(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9_-]/g, "");
}

/**
 * The reason for a handle `CheckHandle` answered as not available (its
 * `reason`: `TAKEN`, `RESERVED`, `INVALID_FORMAT`), as the reasons a save
 * would be refused with.
 */
export function handleRefusal(reason: string): string {
  return reason === "TAKEN"
    ? "HANDLE_TAKEN"
    : reason === "RESERVED"
      ? "HANDLE_RESERVED"
      : "HANDLE_INVALID";
}

export const bioRule = v.pipe(v.string(), v.trim(), v.maxGraphemes(BIO_MAX, "BIO_TOO_LONG"));

export const schoolNameRule = v.pipe(
  v.string(),
  v.trim(),
  v.maxGraphemes(SCHOOL_NAME_MAX, "SCHOOL_NAME_INVALID"),
  v.regex(NO_CONTROLS, "SCHOOL_NAME_INVALID"),
);

// ── The プロフ帳 (identity `extras.rs`) ──

export const PRONOUNS_MAX = 24;
export const LONG_BIO_MAX = 2000;
export const CARD_QUESTION_MAX = 60;
export const CARD_ANSWER_MAX = 200;
export const OSHI_NAME_MAX = 40;
export const TAG_NAME_MAX = 24;
export const LINK_TITLE_MAX = 40;

/** A one-line text of at most `max` graphemes after trimming, without control characters (`single_line`). */
const singleLine = (max: number, reason: string) =>
  v.pipe(v.string(), v.trim(), v.maxGraphemes(max, reason), v.regex(NO_CONTROLS, reason));

/**
 * `ENFP`, `infj-t`; empty clears it. Only ASCII letters are upper-cased, as
 * the server does (`to_ascii_uppercase`): `toUpperCase` would also turn a
 * dotless `ı` into `I` and a long `ſ` into `S`, which the server refuses.
 */
export const mbtiRule = v.pipe(
  v.string(),
  v.trim(),
  v.transform((text) => text.replace(/[a-z]/g, (letter) => letter.toUpperCase())),
  v.regex(/^(?:[EI][SN][TF][JP](?:-[AT])?)?$/, "MBTI_INVALID"),
);

export const pronounsRule = singleLine(PRONOUNS_MAX, "PRONOUNS_INVALID");

/** Line breaks and tabs are kept; other control characters are refused. */
export const longBioRule = v.pipe(
  v.string(),
  v.trim(),
  v.transform((text) => text.replaceAll("\r\n", "\n")),
  v.maxGraphemes(LONG_BIO_MAX, "LONG_BIO_TOO_LONG"),
  v.regex(/^(?:\P{Cc}|[\n\t])*$/u, "LONG_BIO_TOO_LONG"),
);

/** The question of a card of one's own (one without a prompt): 1–60 characters on one line. */
export const cardQuestionRule = v.pipe(
  singleLine(CARD_QUESTION_MAX, "CARD_INVALID"),
  v.minGraphemes(1, "CARD_INVALID"),
);

/** An answer of 1–200 characters; line breaks kept. */
export const cardAnswerRule = v.pipe(
  v.string(),
  v.trim(),
  v.transform((text) => text.replaceAll("\r\n", "\n")),
  v.minGraphemes(1, "CARD_INVALID"),
  v.maxGraphemes(CARD_ANSWER_MAX, "CARD_INVALID"),
  v.regex(/^(?:\P{Cc}|\n)*$/u, "CARD_INVALID"),
);

export const oshiNameRule = v.pipe(
  singleLine(OSHI_NAME_MAX, "OSHI_INVALID"),
  v.minGraphemes(1, "OSHI_INVALID"),
);

/** One emoji at most, and no letters or digits (`extras.rs`). */
export const oshiEmojiRule = v.pipe(
  v.string(),
  v.trim(),
  v.maxGraphemes(1, "OSHI_INVALID"),
  v.regex(/^[^A-Za-z0-9]*$/, "OSHI_INVALID"),
);

/**
 * A web address as the server takes it (`validate_link_url`): http(s), or
 * https only; a host with a dot; no user name or password; at most 500
 * characters as stored. WHATWG URL reads it as the server's parser does.
 */
function linkUrlOk(text: string, httpsOnly: boolean): boolean {
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return false;
  }
  const schemeOk = httpsOnly ? url.protocol === "https:" : /^https?:$/.test(url.protocol);
  return (
    schemeOk &&
    url.hostname.includes(".") &&
    url.username === "" &&
    url.password === "" &&
    Array.from(url.href).length <= 500
  );
}

/** A 推し's page: none, or an https address. */
export const oshiUrlRule = v.pipe(
  v.string(),
  v.trim(),
  v.check((text) => text === "" || linkUrlOk(text, true), "OSHI_INVALID"),
);

/** A favourite thing: 1–24 characters, inner spaces as one, no `#` or `,`. */
export const tagNameRule = v.pipe(
  v.string(),
  v.transform((text) => text.split(/\s+/u).filter(Boolean).join(" ")),
  v.minGraphemes(1, "TAG_INVALID"),
  v.maxGraphemes(TAG_NAME_MAX, "TAG_INVALID"),
  v.regex(/^[^\p{Cc}#,]*$/u, "TAG_INVALID"),
);

/** A link: an http(s) address (a row left empty is dropped, not sent). */
export const linkUrlRule = v.pipe(
  v.string(),
  v.trim(),
  v.check((text) => linkUrlOk(text, false), "LINK_INVALID"),
);

export const linkTitleRule = singleLine(LINK_TITLE_MAX, "LINK_INVALID");
