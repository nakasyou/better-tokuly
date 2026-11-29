import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { payoutAmountRule, payoutDestinationRule, payoutNoteRule } from "./rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the payout rules", () => {
  const amount = payoutAmountRule(2500n, 1000n);

  it("take amounts between the minimum and what is available, however typed", () => {
    for (const ok of ["1000", "2,500", "２５００"]) expect(reason(amount, ok), ok).toBeUndefined();
  });

  it("name what is wrong with an amount as the server would", () => {
    expect(reason(amount, "")).toBe("AMOUNT_INVALID");
    expect(reason(amount, "12a")).toBe("AMOUNT_INVALID");
    expect(reason(payoutAmountRule(2500n, 0n), "0")).toBe("AMOUNT_INVALID");
    expect(reason(amount, "999")).toBe("PAYOUT_BELOW_MINIMUM");
    expect(reason(amount, "2501")).toBe("INSUFFICIENT_EARNINGS");
  });

  it("want a destination, and keep it and the note to 500 characters", () => {
    expect(reason(payoutDestinationRule, "  ")).toBe("PAYOUT_DESTINATION_INVALID");
    expect(reason(payoutDestinationRule, "🏦".repeat(500))).toBeUndefined();
    expect(reason(payoutDestinationRule, "a".repeat(501))).toBe("PAYOUT_DESTINATION_INVALID");
    expect(reason(payoutNoteRule, "")).toBeUndefined();
    expect(reason(payoutNoteRule, "a".repeat(501))).toBe("PAYOUT_NOTE_TOO_LONG");
  });
});
