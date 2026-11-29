import * as v from "valibot";

/**
 * The rule of a comment's text as the composer and the edit form check it
 * before sending: the server's (engagement `text.rs`), with its reasons as
 * the messages. The text is counted as it will be stored: line endings
 * unified, control characters dropped, trimmed; and in code points, as the
 * server counts, not in the UTF-16 units of `String.length`. Move to the
 * proto (`buf.validate`) with engagement's rules.
 */

export const COMMENT_MAX = 1000;
/**
 * The field's `maxLength`, which counts UTF-16 units: room for 1000 code
 * points of two units each (emoji), and for space the server trims.
 */
export const COMMENT_INPUT_MAX = COMMENT_MAX * 2 + 200;

/** A comment's text as the server stores it (`text::clean`). */
export function cleanComment(text: string): string {
  return text
    .replace(/\r\n?/g, "\n")
    .replace(/[^\P{Cc}\n]/gu, "")
    .trim();
}

/** How long a comment counts as, for the counter beside it. */
export const commentLength = (text: string) => Array.from(cleanComment(text)).length;

/** The text of a comment; empty is fine when it carries a stamp or an image. */
export function commentTextRule(hasAttachment: boolean) {
  return v.pipe(
    v.string(),
    v.transform(cleanComment),
    v.check((text) => text !== "" || hasAttachment, "COMMENT_EMPTY"),
    v.check((text) => Array.from(text).length <= COMMENT_MAX, "COMMENT_TOO_LONG"),
  );
}

/** The reason the server would refuse this comment's text with, or undefined when it takes it. */
export function commentRefusal(text: string, hasAttachment: boolean): string | undefined {
  return v.safeParse(commentTextRule(hasAttachment), text).issues?.[0]?.message;
}
