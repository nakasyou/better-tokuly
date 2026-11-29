import * as v from "valibot";

/**
 * The rules of the channel form as it checks them before saving: the
 * server's (video `validate.rs`), with its reasons as the messages. Lengths
 * count graphemes after trimming, as the server does; the handle follows a
 * person's (`@tokuly/core/profile/rules`). Move to the proto
 * (`buf.validate`) with video's rules.
 */

export const CHANNEL_NAME_MAX = 50;
export const CHANNEL_DESCRIPTION_MAX = 1000;
export const CHANNEL_LINKS_MAX = 5;
export const LINK_TITLE_MAX = 30;
/** UTF-8 bytes, as the server measures a link (`MAX_LINK_URL`). */
export const LINK_URL_MAX_BYTES = 500;

export const channelNameRule = v.pipe(
  v.string(),
  v.trim(),
  v.minGraphemes(1, "CHANNEL_NAME_INVALID"),
  v.maxGraphemes(CHANNEL_NAME_MAX, "CHANNEL_NAME_INVALID"),
  v.regex(/^\P{Cc}*$/u, "CHANNEL_NAME_INVALID"),
);

/** Line breaks and tabs are fine; other control characters are not. */
export const channelDescriptionRule = v.pipe(
  v.string(),
  v.trim(),
  v.maxGraphemes(CHANNEL_DESCRIPTION_MAX, "CHANNEL_DESCRIPTION_TOO_LONG"),
  v.regex(/^(?:\P{Cc}|[\n\r\t])*$/u, "CHANNEL_DESCRIPTION_TOO_LONG"),
);

/** An absolute http(s) address with a host, at most 500 bytes (`is_web_url`). */
function webUrl(text: string): boolean {
  if (new TextEncoder().encode(text).length > LINK_URL_MAX_BYTES) return false;
  try {
    const url = new URL(text);
    return (url.protocol === "http:" || url.protocol === "https:") && url.host !== "";
  } catch {
    return false;
  }
}

/** A link's title: 1–30 characters on one line (every link sent needs one). */
export const linkTitleRule = v.pipe(
  v.string(),
  v.trim(),
  v.minGraphemes(1, "CHANNEL_LINKS_INVALID"),
  v.maxGraphemes(LINK_TITLE_MAX, "CHANNEL_LINKS_INVALID"),
  v.regex(/^\P{Cc}*$/u, "CHANNEL_LINKS_INVALID"),
);

export const linkUrlRule = v.pipe(v.string(), v.trim(), v.check(webUrl, "CHANNEL_LINKS_INVALID"));
