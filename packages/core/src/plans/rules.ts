import * as v from "valibot";

/**
 * The rules of the date poll form as it checks them before sending: the
 * server's (plans `polls.rs`, `input.rs`), with its reasons as the messages.
 * Lengths count graphemes of the text as stored (control characters
 * dropped, trimmed; one-line texts with line breaks as spaces). Move to the
 * proto (`buf.validate`) with plans' rules.
 */

export const POLL_TITLE_MAX = 80;
export const POLL_DESCRIPTION_MAX = 1000;
export const POLL_SLOTS_MAX = 30;
const DEADLINE_DAYS_MAX = 366;

/** Text as the server stores it (`input::clean`). */
function cleaned(text: string, multiline: boolean): string {
  return text
    .replace(/[\n\t]/g, (c) => (c === "\n" && multiline ? "\n" : " "))
    .replace(/[^\P{Cc}\n]/gu, "")
    .trim();
}

export const pollTitleRule = v.pipe(
  v.string(),
  v.transform((text) => cleaned(text, false)),
  v.minGraphemes(1, "TITLE_REQUIRED"),
  v.maxGraphemes(POLL_TITLE_MAX, "TITLE_TOO_LONG"),
);

export const pollDescriptionRule = v.pipe(
  v.string(),
  v.transform((text) => cleaned(text, true)),
  v.maxGraphemes(POLL_DESCRIPTION_MAX, "DESCRIPTION_TOO_LONG"),
);

/** The candidates the picked days (and times) make: 1–30. */
export const pollSlotsRule = v.pipe(
  v.array(v.unknown()),
  v.minLength(1, "SLOTS_REQUIRED"),
  v.maxLength(POLL_SLOTS_MAX, "TOO_MANY_SLOTS"),
);

/** No deadline, or one after `now` and within a year (ms since epoch). */
export function pollDeadlineRule(now: number) {
  return v.pipe(
    v.optional(v.number()),
    v.check(
      (at) => at === undefined || (at > now && at <= now + DEADLINE_DAYS_MAX * 86_400_000),
      "DEADLINE_INVALID",
    ),
  );
}
