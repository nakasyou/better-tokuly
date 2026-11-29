import * as v from "valibot";
import { describe, expect, it } from "vitest";
import {
  bioRule,
  cardAnswerRule,
  cardQuestionRule,
  displayNameRule,
  handleInput,
  handleRefusal,
  handleRule,
  linkTitleRule,
  linkUrlRule,
  longBioRule,
  mbtiRule,
  oshiEmojiRule,
  oshiNameRule,
  oshiUrlRule,
  pronounsRule,
  schoolNameRule,
  tagNameRule,
} from "./rules";

/** The reason a rule refuses `value` with, or undefined when it takes it. */
const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the profile rules", () => {
  it("count a name in graphemes after trimming, as the server does", () => {
    expect(reason(displayNameRule, "  とくり  ")).toBeUndefined();
    expect(reason(displayNameRule, "👨‍👩‍👧".repeat(40))).toBeUndefined();
    expect(reason(displayNameRule, "あ".repeat(41))).toBe("DISPLAY_NAME_INVALID");
    expect(reason(displayNameRule, "   ")).toBe("DISPLAY_NAME_INVALID");
    expect(reason(displayNameRule, "a\nb")).toBe("DISPLAY_NAME_INVALID");
  });

  it("take a handle of 3–24 handle characters that starts with a letter or digit", () => {
    for (const ok of ["abc", "toku_zou-1", "1abc", "a".repeat(24)])
      expect(reason(handleRule, ok), ok).toBeUndefined();
    for (const bad of ["ab", "_abc", "-abc", "a".repeat(25), "Abc", "a b"])
      expect(reason(handleRule, bad), bad).toBe("HANDLE_INVALID");
    expect(handleInput("@Toku Zou!")).toBe("tokuzou");
    expect(["TAKEN", "RESERVED", "INVALID_FORMAT"].map(handleRefusal)).toEqual([
      "HANDLE_TAKEN",
      "HANDLE_RESERVED",
      "HANDLE_INVALID",
    ]);
  });

  it("limit the bio and the school", () => {
    expect(reason(bioRule, "あ".repeat(300))).toBeUndefined();
    expect(reason(bioRule, "あ".repeat(301))).toBe("BIO_TOO_LONG");
    expect(reason(schoolNameRule, "")).toBeUndefined();
    expect(reason(schoolNameRule, "あ".repeat(61))).toBe("SCHOOL_NAME_INVALID");
  });
});

describe("the プロフ帳 rules", () => {
  it("read MBTI in any case, with a variant, and an empty one as none", () => {
    for (const ok of ["", "ENFP", "infj-t", " Istj-A "])
      expect(reason(mbtiRule, ok), ok).toBeUndefined();
    // Letters that only Unicode upper-casing makes E, I, S… stay wrong, as on the server.
    for (const bad of ["ENF", "ABCD", "ENFP-X", "ENFPT", "ınfp", "eſtj"])
      expect(reason(mbtiRule, bad), bad).toBe("MBTI_INVALID");
  });

  it("keep one-line texts and the long bio within their lengths", () => {
    expect(reason(pronounsRule, "she/her")).toBeUndefined();
    expect(reason(pronounsRule, "あ".repeat(25))).toBe("PRONOUNS_INVALID");
    expect(reason(longBioRule, "一行目\n\t二行目")).toBeUndefined();
    expect(reason(longBioRule, "あ".repeat(2001))).toBe("LONG_BIO_TOO_LONG");
    expect(reason(longBioRule, "a\u0007b")).toBe("LONG_BIO_TOO_LONG");
  });

  it("want a question on a card of one's own and an answer on every card", () => {
    expect(reason(cardQuestionRule, "好きな季節は？")).toBeUndefined();
    expect(reason(cardQuestionRule, " ")).toBe("CARD_INVALID");
    expect(reason(cardAnswerRule, "夏！\n海に行きたい")).toBeUndefined();
    expect(reason(cardAnswerRule, "")).toBe("CARD_INVALID");
    expect(reason(cardAnswerRule, "あ".repeat(201))).toBe("CARD_INVALID");
  });

  it("take a 推し with a name, one emoji at most and an https page", () => {
    expect(reason(oshiNameRule, "")).toBe("OSHI_INVALID");
    expect(reason(oshiEmojiRule, "💜")).toBeUndefined();
    expect(reason(oshiEmojiRule, "👨‍👩‍👧")).toBeUndefined();
    expect(reason(oshiEmojiRule, "💜💜")).toBe("OSHI_INVALID");
    expect(reason(oshiEmojiRule, "A")).toBe("OSHI_INVALID");
    expect(reason(oshiUrlRule, "")).toBeUndefined();
    expect(reason(oshiUrlRule, "https://example.com/oshi")).toBeUndefined();
    expect(reason(oshiUrlRule, "http://example.com/")).toBe("OSHI_INVALID");
  });

  it("take favourite things and links as the server does", () => {
    expect(reason(tagNameRule, "  ラーメン   二郎 ")).toBeUndefined();
    for (const bad of ["", "a#b", "a,b", "あ".repeat(25)])
      expect(reason(tagNameRule, bad), bad).toBe("TAG_INVALID");
    expect(reason(linkUrlRule, "http://example.com/me")).toBeUndefined();
    for (const bad of [
      "example.com",
      "https://localhost/",
      "https://u:p@example.com/",
      "ftp://example.com/",
    ])
      expect(reason(linkUrlRule, bad), bad).toBe("LINK_INVALID");
    expect(reason(linkTitleRule, "")).toBeUndefined();
    expect(reason(linkTitleRule, "あ".repeat(41))).toBe("LINK_INVALID");
  });
});
