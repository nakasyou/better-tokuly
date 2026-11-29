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
 * Whether `text` passes identity's `validate_email`, which is the server's own
 * policy rather than a standard. It must match exactly: valibot's `email()`
 * refuses addresses the server takes (`o'brien@…`, a punycode domain such as
 * `xn--r8jz45g.jp`), and its `rfcEmail()` differs both ways (`a@localhost`).
 * Lower case, at most 254 bytes. A local part of 1–64 printable ASCII
 * characters. A domain of `a-z`, `0-9`, `.` and `-` with a dot, which neither
 * starts nor ends it.
 */
function serverTakesAddress(text: string): boolean {
  const email = text.toLowerCase();
  const at = email.indexOf("@");
  if (at < 0 || new TextEncoder().encode(email).length > 254) return false;
  const local = email.slice(0, at);
  const domain = email.slice(at + 1);
  return (
    local.length > 0 &&
    local.length <= 64 &&
    /^[\x21-\x3f\x41-\x7e]+$/.test(local) &&
    domain.includes(".") &&
    !domain.startsWith(".") &&
    !domain.endsWith(".") &&
    /^[a-z0-9.-]+$/.test(domain)
  );
}

export const emailRule = v.pipe(
  v.string(),
  v.trim(),
  v.nonEmpty("EMAIL_INVALID"),
  v.check(serverTakesAddress, "EMAIL_INVALID"),
);

/**
 * A new password: its length in code points, as `SignUpRequest.password`'s
 * proto rules say (`PASSWORD_TOO_SHORT`, `PASSWORD_TOO_LONG`). Reset and
 * change carry the same rules. Too common a password stays the server's.
 */
export const newPasswordRule = protoStringRule(identity.SignUpRequestSchema, "password");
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
