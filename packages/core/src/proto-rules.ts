import {
  maxItems,
  maxLength,
  minItems,
  minLength,
  mustBeTrue,
  ruleKinds,
  ruleReason,
} from "@tokuly/api";
import * as v from "valibot";

/**
 * Valibot rules read from a proto field's `buf.validate` rules
 * (docs/validation.md), with the reasons the server refuses by: a form
 * checks what the server checks, from the one place it is written. The
 * rules a form can run at once (lengths, list sizes, a required `true`).
 *
 * A field with any other rule (`ignore`, `required`, a byte length, a
 * pattern, a CEL expression…) is refused when its rule is built: the form
 * would be looser or stricter than the server without anyone seeing it, so
 * in development and tests the module fails to load, and its tests with it,
 * until the adapter reads that rule too or the form checks the field another
 * way. A production build logs it instead (`readsAll`).
 */

type Schema = Parameters<typeof maxLength>[0];

const chars = (text: string) => Array.from(text).length;

/**
 * Every rule the field sets must be one of `reads`. One that is not throws in
 * development and in tests, where it fails loudly; in a production build it
 * is logged instead: changes merge before their checks finish, so a new rule
 * in a proto must not blank a page that would still work as before (the
 * server refuses what the form let through). The bundlers (Vite, Metro, and
 * vitest's "test") replace `process.env.NODE_ENV` as written here.
 */
function readsAll(schema: Schema, name: string, reads: readonly string[]) {
  const unread = ruleKinds(schema, name).filter((kind) => !reads.includes(kind));
  if (unread.length === 0) return;
  const message = `proto-rules: ${schema.typeName}.${name} has rules the form would not run: ${unread.join(", ")}`;
  if (process.env.NODE_ENV === "production") console.error(message);
  else throw new Error(message);
}

/** The reason for `rule`, or a generic one when the proto names none (a test then fails). */
const reasonFor = (schema: Schema, name: string, rule: string) =>
  ruleReason(schema, name, rule) ?? "INVALID_ARGUMENT";

/** A string field's length (`string.min_len`, `string.max_len`, in code points). */
export function protoStringRule(schema: Schema, name: string) {
  readsAll(schema, name, ["string.min_len", "string.max_len"]);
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

/** A list field's size (`repeated.min_items`, `repeated.max_items`). */
export function protoItemsRule(schema: Schema, name: string) {
  readsAll(schema, name, ["repeated.min_items", "repeated.max_items"]);
  const min = minItems(schema, name);
  const max = maxItems(schema, name);
  return v.pipe(
    v.array(v.unknown()),
    v.check(
      (items) => min === undefined || items.length >= min,
      reasonFor(schema, name, "repeated.min_items"),
    ),
    v.check(
      (items) => max === undefined || items.length <= max,
      reasonFor(schema, name, "repeated.max_items"),
    ),
  );
}

/**
 * The most entries a list field takes, for a form that offers to add one
 * more (and stops offering at the limit). Throws when the proto names none,
 * so the button cannot lose its limit unseen.
 */
export function protoMaxItems(schema: Schema, name: string): number {
  const max = maxItems(schema, name);
  if (max === undefined)
    throw new Error(`proto-rules: ${schema.typeName}.${name} has no repeated.max_items`);
  return max;
}

/** A bool field that must be `true` (`bool.const = true`). */
export function protoTrueRule(schema: Schema, name: string) {
  readsAll(schema, name, ["bool.const"]);
  const required = mustBeTrue(schema, name);
  return v.pipe(
    v.boolean(),
    v.check((value) => !required || value, reasonFor(schema, name, "bool.const")),
  );
}
