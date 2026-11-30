import * as v from "valibot";
import { describe, expect, it } from "vitest";
import {
  capacityRule,
  placeAddressRule,
  placeNameRule,
  planDescriptionRule,
  planTitleRule,
  pollDeadlineRule,
  pollDescriptionRule,
  pollSlotsRule,
  pollTitleRule,
} from "./rules";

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

describe("the plan rules", () => {
  it("want a title, and keep the texts within their lengths as stored", () => {
    expect(reason(planTitleRule, " カラオケ ")).toBeUndefined();
    expect(reason(planTitleRule, "\n")).toBe("TITLE_REQUIRED");
    expect(reason(planTitleRule, "あ".repeat(81))).toBe("TITLE_TOO_LONG");
    expect(reason(planDescriptionRule, "あ".repeat(2001))).toBe("DESCRIPTION_TOO_LONG");
    expect(reason(placeNameRule, "")).toBeUndefined();
    expect(reason(placeNameRule, "あ".repeat(81))).toBe("PLACE_INVALID");
    expect(reason(placeAddressRule, "あ".repeat(201))).toBe("PLACE_INVALID");
  });

  it("take no limit or 1–10,000 people", () => {
    for (const ok of ["", " 12 ", "10000"]) expect(reason(capacityRule, ok), ok).toBeUndefined();
    for (const bad of ["0", "10001", "1.5", "-3", "abc"])
      expect(reason(capacityRule, bad), bad).toBe("CAPACITY_INVALID");
  });
});
