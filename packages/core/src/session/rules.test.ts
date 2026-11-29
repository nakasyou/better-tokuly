import * as v from "valibot";
import { describe, expect, it } from "vitest";
import {
  acceptTermsRule,
  birthdateRule,
  currentPasswordRule,
  emailRule,
  newPasswordRule,
  totpCodeRule,
  totpOrRecoveryCodeRule,
} from "./rules";

/** The reason a rule refuses `value` with, or undefined when it takes it. */
const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the sign-up rules", () => {
  it("check the address", () => {
    expect(reason(emailRule, " a@example.com ")).toBeUndefined();
    expect(reason(emailRule, "")).toBe("EMAIL_INVALID");
    expect(reason(emailRule, "a@")).toBe("EMAIL_INVALID");
  });

  it("take every address the server takes, and only those (identity `validate_email`)", () => {
    for (const taken of [
      "o'brien@example.com",
      "first.last+tag@example.co.jp",
      "user@xn--r8jz45g.jp",
      "user@example.xn--p1ai",
      "a!#$%&*/=?^`{|}~@example.com",
      "a..b@example.com",
      "x@example.c",
      "Upper@Example.COM",
    ])
      expect(reason(emailRule, taken), taken).toBeUndefined();
    for (const refused of [
      "user@localhost",
      "a@.example.com",
      "a@example.com.",
      "a@x_y.example",
      "a@b@example.com",
      `${"b".repeat(65)}@example.com`,
      `a@${"b".repeat(250)}.jp`,
      "ユーザー@example.com",
      "a@例え.jp",
      "a b@example.com",
    ])
      expect(reason(emailRule, refused), refused).toBe("EMAIL_INVALID");
  });

  it("check the password and the birthdate", () => {
    expect(reason(newPasswordRule, "1234567")).toBe("PASSWORD_TOO_SHORT");
    // Code points, not UTF-16 units: four emoji are four characters.
    expect(reason(newPasswordRule, "🐱🐱🐱🐱🐱🐱🐱")).toBe("PASSWORD_TOO_SHORT");
    expect(reason(newPasswordRule, "x".repeat(257))).toBe("PASSWORD_TOO_LONG");
    const birthdate = birthdateRule("2026-11-29");
    expect(reason(birthdate, "2000-04-02")).toBeUndefined();
    expect(reason(birthdate, "")).toBe("BIRTHDATE_INVALID");
    expect(reason(birthdate, "2026-11-30")).toBe("BIRTHDATE_INVALID");
    expect(reason(birthdate, "1899-12-31")).toBe("BIRTHDATE_INVALID");
    expect(reason(acceptTermsRule, false)).toBe("TERMS_REQUIRED");
  });
});

describe("the two-step verification rules", () => {
  it("take six digits however they are spaced, as the server reads them", () => {
    for (const ok of ["123456", "123 456", " 12-34-56 "])
      expect(reason(totpCodeRule, ok), ok).toBeUndefined();
    for (const bad of ["", "12345", "1234567", "１２３４５６"])
      expect(reason(totpCodeRule, bad), bad).toBe("INVALID_TOTP");
  });

  it("want a code or recovery code, and the current password, typed", () => {
    expect(reason(totpOrRecoveryCodeRule, "k3f9-x2mq")).toBeUndefined();
    expect(reason(totpOrRecoveryCodeRule, "  ")).toBe("INVALID_TOTP");
    expect(reason(currentPasswordRule, "")).toBe("INVALID_CREDENTIALS");
    // Not trimmed: a password may begin or end with a space.
    expect(reason(currentPasswordRule, " ")).toBeUndefined();
  });
});
