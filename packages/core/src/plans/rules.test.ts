import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { pollDeadlineRule, pollDescriptionRule, pollSlotsRule, pollTitleRule } from "./rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the poll rules", () => {
  it("want a title and keep the texts within their lengths", () => {
    expect(reason(pollTitleRule, " 文化祭の打ち上げ ")).toBeUndefined();
    expect(reason(pollTitleRule, " \n\t")).toBe("TITLE_REQUIRED");
    expect(reason(pollTitleRule, "あ".repeat(81))).toBe("TITLE_TOO_LONG");
    expect(reason(pollDescriptionRule, "あ".repeat(1001))).toBe("DESCRIPTION_TOO_LONG");
  });

  it("want 1–30 candidates and a deadline ahead, within a year", () => {
    expect(reason(pollSlotsRule, [])).toBe("SLOTS_REQUIRED");
    expect(
      reason(
        pollSlotsRule,
        Array.from({ length: 31 }, () => ({})),
      ),
    ).toBe("TOO_MANY_SLOTS");
    const now = Date.UTC(2026, 10, 30);
    expect(reason(pollDeadlineRule(now), undefined)).toBeUndefined();
    expect(reason(pollDeadlineRule(now), now + 86_400_000)).toBeUndefined();
    expect(reason(pollDeadlineRule(now), now - 1)).toBe("DEADLINE_INVALID");
    expect(reason(pollDeadlineRule(now), now + 367 * 86_400_000)).toBe("DEADLINE_INVALID");
  });
});
