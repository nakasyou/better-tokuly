import { maxItems, maxLength, minLength, mustBeTrue, ruleReason } from "@tokuly/api";
import * as v from "valibot";

/**
 * Valibot rules read from a proto field's `buf.validate` rules
 * (docs/validation.md), with the reasons the server refuses by: a form
 * checks what the server checks, from the one place it is written. The
 * rules a form can run at once (lengths, list sizes, a required `true`);
 * anything else a field's proto says is the server's answer.
 */

type Schema = Parameters<typeof maxLength>[0];

const chars = (text: string) => Array.from(text).length;

/** The reason for `rule`, or a generic one when the proto names none (a test then fails). */
const reasonFor = (schema: Schema, name: string, rule: string) =>
  ruleReason(schema, name, rule) ?? "INVALID_ARGUMENT";

/** A string field's length (`string.min_len`, `string.max_len`, in code points). */
export function protoStringRule(schema: Schema, name: string) {
  const min = minLength(schema, name);
  const max = maxLength(schema, name);
  return v.pipe(
    v.string(),
    v.check(
      (text) => min === undefined || chars(text) >= min,
      reasonFor(schema, name, "string.min_len"),
    ),
    v.check(
      (text) => max === undefined || chars(text) <= max,
      reasonFor(schema, name, "string.max_len"),
    ),
  );
}

/** A list field's size (`repeated.max_items`). */
export function protoItemsRule(schema: Schema, name: string) {
  const max = maxItems(schema, name);
  return v.pipe(
    v.array(v.unknown()),
    v.check(
      (items) => max === undefined || items.length <= max,
      reasonFor(schema, name, "repeated.max_items"),
    ),
  );
}

/** A bool field that must be `true` (`bool.const = true`). */
export function protoTrueRule(schema: Schema, name: string) {
  const required = mustBeTrue(schema, name);
  return v.pipe(
    v.boolean(),
    v.check((value) => !required || value, reasonFor(schema, name, "bool.const")),
  );
}
