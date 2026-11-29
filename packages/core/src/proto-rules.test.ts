import { identity } from "@tokuly/api";
import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { protoItemsRule, protoStringRule, protoTrueRule } from "./proto-rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("rules read from the protos", () => {
  it("check a string's length in code points, with each bound's own reason", () => {
    const password = protoStringRule(identity.SignUpRequestSchema, "password");
    expect(reason(password, "1234567")).toBe("PASSWORD_TOO_SHORT");
    // Seven emoji are seven characters to the server, fourteen UTF-16 units.
    expect(reason(password, "🐱".repeat(7))).toBe("PASSWORD_TOO_SHORT");
    expect(reason(password, "🐱".repeat(8))).toBeUndefined();
    expect(reason(password, "x".repeat(257))).toBe("PASSWORD_TOO_LONG");
  });

  it("check a list's size and a bool that must be true", () => {
    const oshi = protoItemsRule(identity.OshiListSchema, "items");
    expect(reason(oshi, Array.from({ length: 10 }))).toBeUndefined();
    expect(reason(oshi, Array.from({ length: 11 }))).toBe("TOO_MANY_OSHI");
    const terms = protoTrueRule(identity.SignUpRequestSchema, "acceptTerms");
    expect(reason(terms, false)).toBe("TERMS_REQUIRED");
    expect(reason(terms, true)).toBeUndefined();
  });

  it("take anything a field without rules takes", () => {
    expect(reason(protoStringRule(identity.SignUpRequestSchema, "handle"), "")).toBeUndefined();
  });
});
