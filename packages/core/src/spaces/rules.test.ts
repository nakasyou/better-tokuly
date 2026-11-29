import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { spaceStartRule, spaceTagsRule, spaceTitleRule } from "./rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the room rules", () => {
  it("take a one-line title within the configured length", () => {
    expect(reason(spaceTitleRule(), " 夜のおしゃべり ")).toBeUndefined();
    expect(reason(spaceTitleRule(), "")).toBe("INVALID_TITLE");
    expect(reason(spaceTitleRule(), "a\nb")).toBe("INVALID_TITLE");
    expect(reason(spaceTitleRule(10), "あ".repeat(11))).toBe("INVALID_TITLE");
  });

  it("count tags as typed, each once", () => {
    expect(reason(spaceTagsRule(), "#雑談 #雑談 #ゲーム")).toBeUndefined();
    expect(reason(spaceTagsRule(2), "#a #b #c")).toBe("INVALID_TAGS");
    expect(reason(spaceTagsRule(), `#${"a".repeat(31)}`)).toBe("INVALID_TAGS");
    // The server keeps a `#` from the middle of a tag and then refuses it.
    expect(reason(spaceTagsRule(), "#c#")).toBe("INVALID_TAGS");
    // The server lowercases before it drops repeats: `#Abc #abc` is one tag, not two.
    expect(reason(spaceTagsRule(2), "#Abc #abc #b")).toBeUndefined();
    expect(reason(spaceTagsRule(2), "#Abc #abc #b #c")).toBe("INVALID_TAGS");
  });

  it("plan a room a minute ahead at the earliest, within the days allowed", () => {
    const now = Date.UTC(2026, 10, 30, 12);
    const rule = spaceStartRule(now, 30);
    expect(reason(rule, now + 3_600_000)).toBeUndefined();
    expect(reason(rule, undefined)).toBe("INVALID_SCHEDULE");
    expect(reason(rule, now + 30_000)).toBe("INVALID_SCHEDULE");
    expect(reason(rule, now + 31 * 86_400_000)).toBe("INVALID_SCHEDULE");
  });
});
