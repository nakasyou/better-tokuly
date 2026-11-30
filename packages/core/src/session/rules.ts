import { identity } from "@tokuly/api";
import * as v from "valibot";
import { protoStringRule, protoTrueRule } from "../proto-rules";

/**
 * The rules of the sign-up and sign-in fields that are not on the profile
 * (`@tokuly/core/profile/rules` has those), as forms check them before
 * sending, with the server's reasons as the messages. Where identity's
 * proto has the rule (`buf.validate`: the password's length, the terms), it
 * is read from there (`proto-rules`); the others copy identity's `users.rs`,
 * which checks them in code (the address is its own policy, the birthdate
 * a date). What only the server knows (a taken address, the minimum age, a
 * password that is too common) stays its answer.
 */

/**
 * Whether the server takes `text` as an account's address (core
 * `mail::account_address`, used by identity's `validate_email`). Its syntax
 * is lettre's `Address` (the `email_address` crate: RFC 5321/5322), so this
 * mirrors that grammar rather than valibot's `email()` / `rfcEmail()`, which
 * differ both ways. Then the server's own rules: ASCII, at most 254
 * characters, and a domain that is a host name with a dot, not an IP.
 *
 * - local part, before the last `@`: 1–64 characters, a dot-atom of
 *   `a-z 0-9 !#$%&'*+-/=?^_\`{|}~` (no leading, trailing or double dot), or
 *   a quoted string (`"a b"`, with `\` escapes);
 * - domain: labels of those characters, each starting and ending with a
 *   letter or digit, at most 63 long.
 *
 * Checked against the server's function over 90,000 generated addresses (#932).
 */
const ATEXT = "A-Za-z0-9!#$%&'*+\\-/=?^_`{|}~";
const DOT_ATOM = new RegExp(`^[${ATEXT}]+(?:\\.[${ATEXT}]+)*$`);
const QUOTED = /^"(?:[\x21\x23-\x5B\x5D-\x7E \t]|\\[\x21-\x7E])+"$/;
const LABEL = new RegExp(`^[A-Za-z0-9](?:[${ATEXT}]{0,61}[A-Za-z0-9])?$`);
const IPV4 = /^(?:0|[1-9][0-9]{0,2})(?:\.(?:0|[1-9][0-9]{0,2})){3}$/;

const isIpv4 = (domain: string) =>
  IPV4.test(domain) && domain.split(".").every((part) => Number(part) <= 255);

function serverTakesAddress(text: string): boolean {
  // ASCII before lower case: `toLowerCase` makes the Kelvin sign `K` an ASCII `k`.
  if (!/^\p{ASCII}*$/u.test(text)) return false;
  const email = text.toLowerCase();
  const at = email.lastIndexOf("@");
  if (email.length > 254 || at < 0) return false;
  const local = email.slice(0, at);
  const domain = email.slice(at + 1);
  const quoted = local.length > 2 && local.startsWith('"') && local.endsWith('"');
  return (
    local.length > 0 &&
    local.length <= 64 &&
    (quoted ? QUOTED.test(local) : DOT_ATOM.test(local)) &&
    domain.includes(".") &&
    domain.split(".").every((label) => LABEL.test(label)) &&
    !isIpv4(domain)
  );
}

export const emailRule = v.pipe(
  v.string(),
  // The server trims Unicode white space (Rust's `trim`), which is not quite JavaScript's.
  v.transform((text) => text.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "")),
  v.nonEmpty("EMAIL_INVALID"),
  v.check(serverTakesAddress, "EMAIL_INVALID"),
);

/**
 * A new password: its length in code points, as `SignUpRequest.password`'s
 * proto rules say (`PASSWORD_TOO_SHORT`, `PASSWORD_TOO_LONG`). Reset and
 * change carry the same rules in their own requests, read from there below,
 * so a form follows its own request if they ever part. Too common a
 * password stays the server's.
 */
export const newPasswordRule = protoStringRule(identity.SignUpRequestSchema, "password");

/** The new password of a reset, by `ResetPasswordRequest.new_password`'s own rules. */
export const resetPasswordRule = protoStringRule(
  identity.ResetPasswordRequestSchema,
  "newPassword",
);

/** The new password of a change, by `ChangePasswordRequest.new_password`'s own rules. */
export const changePasswordRule = protoStringRule(
  identity.ChangePasswordRequestSchema,
  "newPassword",
);
/** A date of birth as a date field gives it (`YYYY-MM-DD`), and not after `today` (the same form). */
export function birthdateRule(today: string) {
  return v.pipe(
    v.string(),
    v.isoDate("BIRTHDATE_INVALID"),
    v.minValue("1900-01-01", "BIRTHDATE_INVALID"),
    v.maxValue(today, "BIRTHDATE_INVALID"),
  );
}

/** The terms, which `SignUpRequest.accept_terms` must accept (`TERMS_REQUIRED`). */
export const acceptTermsRule = protoTrueRule(identity.SignUpRequestSchema, "acceptTerms");

/** A code of an authenticator app: six digits once spaces and the like are dropped (`totp::check`). */
export const totpCodeRule = v.pipe(
  v.string(),
  v.check((text) => text.replace(/\D/g, "").length === 6, "INVALID_TOTP"),
);

/** A code of the app or a recovery code (`k3f9-x2mq`): the server tells which it is. */
export const totpOrRecoveryCodeRule = v.pipe(v.string(), v.trim(), v.nonEmpty("INVALID_TOTP"));

/** The current password, asked before a change that could lock the account. */
export const currentPasswordRule = v.pipe(v.string(), v.nonEmpty("INVALID_CREDENTIALS"));
