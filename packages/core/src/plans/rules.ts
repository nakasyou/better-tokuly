import { plans } from "@tokuly/api";
import * as v from "valibot";
import { protoItemsRule } from "../proto-rules";

/**
 * The rules of the date poll and plan forms as they check them before
 * sending: the server's (plans `polls.rs`, `plan.rs`, `input.rs`), with its
 * reasons as the messages; plans' proto has none of these (they are counted
 * in graphemes of the cleaned text).
 * Lengths count graphemes of the text as stored (control characters
 * dropped, trimmed; one-line texts with line breaks as spaces).
 */

export const POLL_TITLE_MAX = 80;
export const POLL_DESCRIPTION_MAX = 1000;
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

/** The candidates the picked days (and times) make, by `CreatePollRequest.slots`'s rules (1–30). */
export const pollSlotsRule = protoItemsRule(plans.CreatePollRequestSchema, "slots");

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

// ── A plan (plans `plan.rs`) ──

export const PLAN_TITLE_MAX = 80;
export const PLAN_DESCRIPTION_MAX = 2000;
export const PLACE_NAME_MAX = 80;
export const PLACE_ADDRESS_MAX = 200;
export const CAPACITY_MAX = 10_000;

/** A one-line text of at most `max` graphemes as stored (`input::line`); empty is fine. */
const line = (max: number, reason: string) =>
  v.pipe(
    v.string(),
    v.transform((text) => cleaned(text, false)),
    v.maxGraphemes(max, reason),
  );

export const planTitleRule = v.pipe(
  v.string(),
  v.transform((text) => cleaned(text, false)),
  v.minGraphemes(1, "TITLE_REQUIRED"),
  v.maxGraphemes(PLAN_TITLE_MAX, "TITLE_TOO_LONG"),
);

export const planDescriptionRule = v.pipe(
  v.string(),
  v.transform((text) => cleaned(text, true)),
  v.maxGraphemes(PLAN_DESCRIPTION_MAX, "DESCRIPTION_TOO_LONG"),
);

export const placeNameRule = line(PLACE_NAME_MAX, "PLACE_INVALID");
export const placeAddressRule = line(PLACE_ADDRESS_MAX, "PLACE_INVALID");

/** Empty for no limit, or a whole number of people from 1 to 10,000 (`capacity`). */
export const capacityRule = v.pipe(
  v.string(),
  v.trim(),
  v.check(
    (text) =>
      text === "" || (/^\d+$/.test(text) && Number(text) >= 1 && Number(text) <= CAPACITY_MAX),
    "CAPACITY_INVALID",
  ),
);
