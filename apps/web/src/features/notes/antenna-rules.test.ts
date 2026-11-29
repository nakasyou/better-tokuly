import * as v from "valibot";
import { describe, expect, it } from "vitest";
import {
  antennaNameRule,
  antennaUsersRule,
  excludeWordsRule,
  keywordGroupRule,
  keywordGroupsOf,
} from "./antenna-rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the antenna rules", () => {
  it("take a name of 1–30 characters, its line breaks as spaces", () => {
    expect(reason(antennaNameRule, "ねこ\nの話")).toBeUndefined();
    expect(reason(antennaNameRule, " \u0007 ")).toBe("INVALID_NAME");
    expect(reason(antennaNameRule, "あ".repeat(31))).toBe("INVALID_NAME");
  });

  it("count words as the server folds them: case and width alike, each once", () => {
    // Five words after folding: `Cat` and `ｃａｔ` are the one `cat`.
    expect(reason(keywordGroupRule, "Cat ｃａｔ 映画 アニメ 漫画 音楽")).toBeUndefined();
    expect(reason(keywordGroupRule, "犬 cat")).toBe("INVALID_KEYWORDS");
    expect(reason(keywordGroupRule, "aa bb cc dd ee ff")).toBe("INVALID_KEYWORDS");
    expect(reason(keywordGroupRule, "a".repeat(51))).toBe("INVALID_KEYWORDS");
    // An excluded word may be one character.
    expect(reason(excludeWordsRule, "犬")).toBeUndefined();
    expect(keywordGroupsOf(["  ", "Cat cat"])).toEqual([["cat"]]);
  });

  it("want 1–50 accounts for an antenna of accounts", () => {
    expect(reason(antennaUsersRule, [])).toBe("INVALID_USERS");
    expect(
      reason(
        antennaUsersRule,
        Array.from({ length: 51 }, () => ({})),
      ),
    ).toBe("INVALID_USERS");
  });
});
