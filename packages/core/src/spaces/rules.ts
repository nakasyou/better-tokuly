import * as v from "valibot";
import { parseTags } from "./model";

/**
 * The rules of a room's form as it checks them before saving: the server's
 * (spaces `rules.rs`), with its reasons as the messages. The limits are the
 * server's configuration (`GetSpacesConfig`); these are its defaults until it
 * has answered. Lengths count code points, as the server does. Move to the
 * proto (`buf.validate`) with spaces' rules.
 */

export const SPACE_TITLE_MAX = 80;
export const SPACE_TAGS_MAX = 5;
export const SPACE_TAG_MAX = 30;

const chars = (text: string) => Array.from(text).length;

/** A title of 1–`max` characters on one line. */
export function spaceTitleRule(max = SPACE_TITLE_MAX) {
  return v.pipe(
    v.string(),
    v.trim(),
    v.check((text) => chars(text) >= 1 && chars(text) <= max, "INVALID_TITLE"),
    v.regex(/^\P{Cc}*$/u, "INVALID_TITLE"),
  );
}

/** One tag as the server stores it (`rules::tag`): lower case. */
const stored = (tag: string) => tag.toLowerCase();

/** One tag the server takes: 1–30 characters as stored, no `#` left inside. */
const tagFits = (tag: string) => chars(tag) <= SPACE_TAG_MAX && !/[#＃\p{Cc}]/u.test(tag);

/**
 * The tags as typed (`#a b`): each one the server takes, and at most `max`
 * once tags that differ only in case are one (the server lowercases, then
 * drops repeats).
 */
export function spaceTagsRule(max = SPACE_TAGS_MAX) {
  return v.pipe(
    v.string(),
    v.transform((typed) => parseTags(typed).map(stored)),
    v.check((tags) => new Set(tags).size <= max && tags.every(tagFits), "INVALID_TAGS"),
  );
}

/** A start at least a minute from `now` and within `maxDays` (ms since epoch, or none). */
export function spaceStartRule(now: number, maxDays: number) {
  return v.pipe(
    v.optional(v.number()),
    v.check(
      (at) => at !== undefined && at >= now + 60_000 && at <= now + maxDays * 86_400_000,
      "INVALID_SCHEDULE",
    ),
  );
}
