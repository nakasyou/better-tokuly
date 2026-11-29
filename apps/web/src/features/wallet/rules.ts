import * as v from "valibot";
import { parseCoins } from "./format";

/**
 * The rules of the payout request form as it checks them before sending:
 * the server's (wallet `payouts.rs`), with its reasons as the messages. How
 * much the account has earned is the server's answer too; the form checks
 * against what it was told is available. Move to the proto (`buf.validate`)
 * with wallet's rules.
 */

export const PAYOUT_TEXT_MAX = 500;
/** The most coins one posting moves (`postings::MAX_AMOUNT`). */
const AMOUNT_MAX = 100_000_000n;

const chars = (text: string) => Array.from(text).length;

/** The amount as typed (`1,200`, full-width digits): 1 or more, at least `minimum`, at most `available`. */
export function payoutAmountRule(available: bigint, minimum: bigint) {
  return v.pipe(
    v.string(),
    v.transform(parseCoins),
    v.check((coins) => coins !== undefined && coins >= 1n && coins <= AMOUNT_MAX, "AMOUNT_INVALID"),
    v.check((coins) => (coins ?? 0n) <= available, "INSUFFICIENT_EARNINGS"),
    v.check((coins) => (coins ?? 0n) >= minimum, "PAYOUT_BELOW_MINIMUM"),
  );
}

export const payoutDestinationRule = v.pipe(
  v.string(),
  v.trim(),
  v.check((text) => text !== "" && chars(text) <= PAYOUT_TEXT_MAX, "PAYOUT_DESTINATION_INVALID"),
);

export const payoutNoteRule = v.pipe(
  v.string(),
  v.trim(),
  v.check((text) => chars(text) <= PAYOUT_TEXT_MAX, "PAYOUT_NOTE_TOO_LONG"),
);
