import { community, identity, plans, ruleKinds } from "@tokuly/api";
import * as v from "valibot";
import { describe, expect, it, vi } from "vitest";
import { protoItemsRule, protoMaxItems, protoStringRule, protoTrueRule } from "./proto-rules";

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

  it("refuse to stand for a field with a rule they do not run", () => {
    // A pattern the form would not run: a length-only rule would let through what the server refuses.
    const withPattern = Object.values(identity)
      .filter(
        (value): value is typeof identity.SignUpRequestSchema =>
          typeof value === "object" &&
          value !== null &&
          "kind" in value &&
          value.kind === "message",
      )
      .flatMap((schema) => schema.fields.map((field) => ({ schema, field })))
      .find(({ schema, field }) =>
        ruleKinds(schema, field.localName).some((kind) => kind === "string.pattern"),
      );
    expect(withPattern).toBeDefined();
    if (withPattern)
      expect(() => protoStringRule(withPattern.schema, withPattern.field.localName)).toThrow(
        /string\.pattern/,
      );
  });

  it("read a list's least and most entries, and refuse to stand for a list with no limit", () => {
    const slots = protoItemsRule(plans.CreatePollRequestSchema, "slots");
    expect(reason(slots, [])).toBe("SLOTS_REQUIRED");
    expect(reason(slots, Array.from({ length: 31 }))).toBe("TOO_MANY_SLOTS");
    expect(protoMaxItems(community.CreateCommunityRequestSchema, "rules")).toBe(20);
    expect(() => protoMaxItems(community.CreateCommunityRequestSchema, "tags")).toThrow(
      /no repeated\.max_items/,
    );
  });

  it("only log an unread rule in a production build, where a page must keep working", () => {
    const field = Object.values(identity)
      .filter(
        (value): value is typeof identity.SignUpRequestSchema =>
          typeof value === "object" &&
          value !== null &&
          "kind" in value &&
          value.kind === "message",
      )
      .flatMap((schema) => schema.fields.map((f) => ({ schema, name: f.localName })))
      .find(({ schema, name }) => ruleKinds(schema, name).includes("string.pattern"));
    if (!field) throw new Error("no field with a pattern to try");
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    vi.stubEnv("NODE_ENV", "production");
    try {
      expect(() => protoStringRule(field.schema, field.name)).not.toThrow();
      expect(logged).toHaveBeenCalledWith(expect.stringMatching(/string\.pattern/));
    } finally {
      vi.unstubAllEnvs();
      logged.mockRestore();
    }
  });
});
