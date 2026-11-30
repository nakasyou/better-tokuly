import {
  type DescField,
  type DescMessage,
  getOption,
  hasOption,
  isFieldSet,
  type MessageShape,
} from "@bufbuild/protobuf";
import type { Validator } from "@bufbuild/protovalidate";
import {
  type FieldRules,
  FieldRulesSchema,
  field as fieldRules,
} from "./gen/buf/validate/validate_pb.js";
import { reason, rule_reasons } from "./gen/tokuly/common/v1/options_pb.js";

/**
 * The request rules of the protos (`buf.validate`, docs/validation.md), for
 * forms: the same rules the server refuses a request by, with the same
 * reasons, so a form can say what is wrong before anything is sent.
 */

function fieldOf(schema: DescMessage, name: string): DescField | undefined {
  return schema.fields.find((field) => field.name === name || field.localName === name);
}

/** The `buf.validate` rules of a field (by its proto or TypeScript name). */
export function rulesOf(schema: DescMessage, name: string): FieldRules | undefined {
  const field = fieldOf(schema, name);
  return field && hasOption(field, fieldRules) ? getOption(field, fieldRules) : undefined;
}

/**
 * Every rule a field's `buf.validate` sets, by its proto name: `required`,
 * `ignore`, `cel`, and the rules of its type (`string.min_len`,
 * `repeated.max_items`, `bool.const`…). `example` values are documentation,
 * not rules, and are left out. A form that runs some of a field's rules
 * itself checks this list, so that a rule it does not run cannot go unseen.
 */
export function ruleKinds(schema: DescMessage, name: string): string[] {
  const rules = rulesOf(schema, name);
  if (!rules) return [];
  const kinds = FieldRulesSchema.fields
    .filter((field) => field.oneof?.name !== "type" && isFieldSet(rules, field))
    .map((field) => field.name);
  const typed = FieldRulesSchema.fields.find(
    (field) => field.oneof?.name === "type" && field.localName === rules.type.case,
  );
  if (typed?.message && rules.type.value) {
    const value = rules.type.value as MessageShape<DescMessage>;
    for (const field of typed.message.fields)
      if (field.name !== "example" && isFieldSet(value, field))
        kinds.push(`${typed.name}.${field.name}`);
  }
  return kinds;
}

/** The most characters (code points, as the server counts) a string field takes. */
export function maxLength(schema: DescMessage, name: string): number | undefined {
  const rules = rulesOf(schema, name)?.type;
  return rules?.case === "string" && rules.value.maxLen !== undefined
    ? Number(rules.value.maxLen)
    : undefined;
}

/** The fewest characters (code points) a string field takes. */
export function minLength(schema: DescMessage, name: string): number | undefined {
  const rules = rulesOf(schema, name)?.type;
  return rules?.case === "string" && rules.value.minLen !== undefined
    ? Number(rules.value.minLen)
    : undefined;
}

/** The fewest entries a list field takes. */
export function minItems(schema: DescMessage, name: string): number | undefined {
  const rules = rulesOf(schema, name)?.type;
  return rules?.case === "repeated" && rules.value.minItems !== undefined
    ? Number(rules.value.minItems)
    : undefined;
}

/** The most entries a list field takes. */
export function maxItems(schema: DescMessage, name: string): number | undefined {
  const rules = rulesOf(schema, name)?.type;
  return rules?.case === "repeated" && rules.value.maxItems !== undefined
    ? Number(rules.value.maxItems)
    : undefined;
}

/** Whether a bool field must be `true` (`bool.const = true`: terms to accept). */
export function mustBeTrue(schema: DescMessage, name: string): boolean {
  const rules = rulesOf(schema, name)?.type;
  return rules?.case === "bool" && rules.value.const === true;
}

/** The reason a field breaking `rule` is refused with: the rule's own reason, or the field's. */
function reasonOfRule(field: DescField, rule: string): string | undefined {
  const own = getOption(field, rule_reasons).find((r) => r.rule === rule);
  return own?.reason || getOption(field, reason) || undefined;
}

/**
 * The reason the server refuses a value of a field with when it breaks
 * `rule` (`string.max_len`, `repeated.max_items`): what a form shows for it.
 */
export function ruleReason(schema: DescMessage, name: string, rule: string): string | undefined {
  const field = fieldOf(schema, name);
  return field && reasonOfRule(field, rule);
}

/** `text` cut to `max` code points: what a field with that `maxLength` accepts. */
export function clip(text: string, max: number | undefined): string {
  if (max === undefined) return text;
  const chars = Array.from(text);
  return chars.length > max ? chars.slice(0, max).join("") : text;
}

/** CEL rules carry their reason as their id (`QUIET_HOURS_INVALID`). */
const REASON = /^[A-Z][A-Z0-9_]*$/;

/** Checks requests against their rules; see {@link requestRules}. */
export interface RequestRules {
  /**
   * The reason the server would refuse this request with (the `errors`
   * texts), or `undefined` when it meets its rules (or they cannot be run here).
   */
  refusal<Desc extends DescMessage>(schema: Desc, message: MessageShape<Desc>): string | undefined;
}

let loading: Promise<RequestRules> | undefined;

/**
 * The rule checker. It brings a CEL and an RE2 engine (about 100 kB), so it
 * is loaded on first use, by the forms that need it.
 */
export function requestRules(): Promise<RequestRules> {
  loading ??= import("@bufbuild/protovalidate").then(
    ({ createValidator }) => checker(createValidator()),
    (error: unknown) => {
      // A failed load (the connection dropped) is tried again next time.
      loading = undefined;
      throw error;
    },
  );
  return loading;
}

function checker(validator: Validator): RequestRules {
  return {
    refusal(schema, message) {
      const result = validator.validate(schema, message);
      if (result.kind === "valid") return undefined;
      // The checker itself failed (a rule it cannot run here): the server decides, as before
      // it has loaded. Refusing would turn every value down.
      if (result.kind === "error") return undefined;
      const [first] = result.error.violations;
      if (!first) return undefined;
      if (REASON.test(first.ruleId)) return first.ruleId;
      const field = first.field.findLast((item): item is DescField => item.kind === "field");
      if (!field) return "INVALID_ARGUMENT";
      // An empty value breaks a format rule as `<rule>_empty` (`string.uuid_empty`): the
      // rule's own reason covers both.
      return reasonOfRule(field, first.ruleId.replace(/_empty$/, "")) ?? "INVALID_ARGUMENT";
    },
  };
}
