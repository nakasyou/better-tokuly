import { community } from "@tokuly/api";
import * as v from "valibot";
import { protoMaxItems } from "../proto-rules";

/**
 * The rules of a community's profile as the creation and settings forms
 * check them before saving: the server's (community `validate.rs`), with its
 * reasons as the messages. Lengths count graphemes of the text as the server
 * stores it: control characters dropped, trimmed, and a one-line text with
 * its runs of blank space made one space. The handle follows a person's
 * (`@tokuly/core/profile/rules`), in a namespace of its own; the school name
 * too. Move to the proto (`buf.validate`) with community's rules.
 */

export const COMMUNITY_NAME_MAX = 50;
export const COMMUNITY_DESCRIPTION_MAX = 1000;
export const COMMUNITY_TAGS_MAX = 10;
export const TAG_MAX = 30;
/** Rules a community may have (`CreateCommunityRequest.rules`, the same on an update). */
export const RULES_MAX = protoMaxItems(community.CreateCommunityRequestSchema, "rules");
export const RULE_TITLE_MAX = 80;
export const RULE_BODY_MAX = 500;
export const QUESTIONS_MAX = 5;
export const QUESTION_MAX = 200;

/** Text as the server stores it (`text::clean`): line breaks kept, other control characters dropped, trimmed. */
export function cleanText(text: string): string {
  return text
    .replace(/\r\n?/g, "\n")
    .replace(/[^\P{Cc}\n]/gu, "")
    .trim();
}

/** One line as the server stores it (`text::clean_line`): runs of blank space made one space. */
export function cleanLine(text: string): string {
  return cleanText(text).split(/\s+/u).filter(Boolean).join(" ");
}

/**
 * Most UTF-8 bytes per character the server lets a text take
 * (`text::fits`): fifty characters stacked with hundreds of combining marks
 * are not fifty characters anyone means to write.
 */
const BYTES_PER_CHAR = 40;

/** At most `max` graphemes, and not, behind that count, more than 40 bytes each. */
const fits = (max: number, reason: string) =>
  [v.maxGraphemes(max, reason), v.maxBytes(max * BYTES_PER_CHAR, reason)] as const;

/** A one-line text of 1–`max` graphemes as stored. */
const line = (max: number, reason: string) =>
  v.pipe(v.string(), v.transform(cleanLine), v.minGraphemes(1, reason), ...fits(max, reason));

/** A text of at most `max` graphemes as stored. */
const text = (max: number, reason: string) =>
  v.pipe(v.string(), v.transform(cleanText), ...fits(max, reason));

export const communityNameRule = line(COMMUNITY_NAME_MAX, "NAME_INVALID");

export const communityDescriptionRule = text(COMMUNITY_DESCRIPTION_MAX, "DESCRIPTION_TOO_LONG");

/** Tags as typed (`#a, b　c`), each as the server stores it: NFKC, lower case, without `#`. */
export function tagsOf(typed: string): string[] {
  const tags = typed
    .split(/[\s,、，]+/)
    .map((tag) =>
      tag
        .replace(/^[#＃]/, "")
        .normalize("NFKC")
        .toLowerCase(),
    )
    .filter(Boolean);
  return [...new Set(tags)];
}

/**
 * Letters, digits and `_`, 1–30 graphemes (`text::normalize_tag`). Rust's
 * `is_alphanumeric` is Unicode Alphabetic or Numeric: Alphabetic also holds
 * the vowel signs of Indic scripts, which are no letters (`\p{L}`).
 */
const tagRule = v.pipe(
  v.string(),
  v.regex(/^[\p{Alphabetic}\p{N}_]+$/u, "TAG_INVALID"),
  v.maxGraphemes(TAG_MAX, "TAG_INVALID"),
);

/** The tags field as typed. */
export const communityTagsRule = v.pipe(
  v.string(),
  v.transform(tagsOf),
  v.array(tagRule),
  v.maxLength(COMMUNITY_TAGS_MAX, "TOO_MANY_TAGS"),
);

export const ruleTitleRule = line(RULE_TITLE_MAX, "RULE_INVALID");
export const ruleBodyRule = text(RULE_BODY_MAX, "RULE_INVALID");
export const joinQuestionRule = line(QUESTION_MAX, "QUESTION_INVALID");
