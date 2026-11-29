import * as v from "valibot";
import { describe, expect, it } from "vitest";
import {
  cleanLine,
  communityDescriptionRule,
  communityNameRule,
  communityTagsRule,
  joinQuestionRule,
  ruleBodyRule,
  ruleTitleRule,
  tagsOf,
} from "./rules";

/** The reason a rule refuses `value` with, or undefined when it takes it. */
const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the community rules", () => {
  it("count a name as the server stores it: one line, in graphemes", () => {
    expect(cleanLine("  テニス\n部\t\u0007 ")).toBe("テニス 部");
    expect(reason(communityNameRule, "放課後ねこ部")).toBeUndefined();
    expect(reason(communityNameRule, "🐱".repeat(50))).toBeUndefined();
    expect(reason(communityNameRule, " \n ")).toBe("NAME_INVALID");
    expect(reason(communityNameRule, "あ".repeat(51))).toBe("NAME_INVALID");
    expect(reason(communityDescriptionRule, "あ".repeat(1001))).toBe("DESCRIPTION_TOO_LONG");
  });

  it("refuse what the server refuses although its graphemes fit: more than 40 bytes each", () => {
    // Five graphemes of 250 combining marks each: about 2500 bytes behind a count of 5 (the cap is 50 × 40).
    const stacked = `a${"\u0301".repeat(250)}`.repeat(5);
    expect(Array.from(new Intl.Segmenter().segment(stacked))).toHaveLength(5);
    expect(reason(communityNameRule, stacked)).toBe("NAME_INVALID");
  });

  it("read tags as typed, as the server normalizes them", () => {
    expect(tagsOf("#テニス, 初心者歓迎　＃ＡＢＣ #テニス")).toEqual([
      "テニス",
      "初心者歓迎",
      "abc",
    ]);
    expect(reason(communityTagsRule, "#テニス #初心者_歓迎")).toBeUndefined();
    expect(reason(communityTagsRule, "#テニス! #ok")).toBe("TAG_INVALID");
    // The server's `is_alphanumeric` takes a Devanagari vowel sign (Alphabetic, not a letter).
    expect(reason(communityTagsRule, "#हिंदी")).toBeUndefined();
    expect(reason(communityTagsRule, `#${"a".repeat(31)}`)).toBe("TAG_INVALID");
    expect(
      reason(communityTagsRule, Array.from({ length: 11 }, (_, i) => `#t${i}`).join(" ")),
    ).toBe("TOO_MANY_TAGS");
  });

  it("want a title on every rule and question, within their lengths", () => {
    expect(reason(ruleTitleRule, "あいさつしよう")).toBeUndefined();
    expect(reason(ruleTitleRule, "")).toBe("RULE_INVALID");
    expect(reason(ruleBodyRule, "あ".repeat(501))).toBe("RULE_INVALID");
    expect(reason(joinQuestionRule, "テニス歴は？")).toBeUndefined();
    expect(reason(joinQuestionRule, " ")).toBe("QUESTION_INVALID");
  });
});
