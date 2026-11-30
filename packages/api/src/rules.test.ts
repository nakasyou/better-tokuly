import { create } from "@bufbuild/protobuf";
import { describe, expect, it } from "vitest";
import * as identity from "./gen/tokuly/identity/v1/identity_pb.js";
import * as notify from "./gen/tokuly/notify/v1/notify_pb.js";
import {
  clip,
  maxItems,
  maxLength,
  minLength,
  mustBeTrue,
  requestRules,
  ruleKinds,
  ruleReason,
  rulesOf,
} from "./rules.js";

describe("rules from the schema", () => {
  it("reads a field's rules by either name", () => {
    expect(maxLength(notify.RegisterDeviceRequestSchema, "device_name")).toBe(100);
    expect(maxLength(notify.RegisterDeviceRequestSchema, "deviceName")).toBe(100);
    expect(rulesOf(notify.RegisterDeviceRequestSchema, "locale")).toBeUndefined();
    expect(maxLength(notify.PausePushRequestSchema, "durationSeconds")).toBeUndefined();
    expect(minLength(identity.SignUpRequestSchema, "password")).toBe(8);
    expect(maxLength(identity.SignUpRequestSchema, "password")).toBe(256);
    expect(maxItems(notify.DeleteNotificationsRequestSchema, "notificationIds")).toBe(200);
    expect(maxItems(notify.RegisterDeviceRequestSchema, "deviceName")).toBeUndefined();
  });

  it("names the reason of each rule, the rule's own before the field's", () => {
    const signUp = identity.SignUpRequestSchema;
    expect(ruleReason(signUp, "password", "string.min_len")).toBe("PASSWORD_TOO_SHORT");
    expect(ruleReason(signUp, "password", "string.max_len")).toBe("PASSWORD_TOO_LONG");
    expect(ruleReason(signUp, "acceptTerms", "bool.const")).toBe("TERMS_REQUIRED");
    expect(ruleReason(signUp, "handle", "string.max_len")).toBeUndefined();
    expect(mustBeTrue(signUp, "acceptTerms")).toBe(true);
    expect(mustBeTrue(signUp, "addAccount")).toBe(false);
  });

  it("lists every rule a field sets, its type's by their proto names", () => {
    const signUp = identity.SignUpRequestSchema;
    expect(ruleKinds(signUp, "password").sort()).toEqual(["string.max_len", "string.min_len"]);
    expect(ruleKinds(signUp, "acceptTerms")).toEqual(["bool.const"]);
    expect(ruleKinds(identity.OshiListSchema, "items")).toEqual(["repeated.max_items"]);
  });

  it("clips by code points, as the server counts", () => {
    expect(clip("あいう😀え", 4)).toBe("あいう😀");
    expect(clip("short", 100)).toBe("short");
    expect(clip("anything", undefined)).toBe("anything");
  });
});

describe("requestRules", () => {
  it("answers with the reason the server would refuse a request with", async () => {
    const rules = await requestRules();
    const quiet = (startMinute: number, endMinute: number) =>
      create(notify.QuietHoursSchema, { enabled: true, startMinute, endMinute });
    expect(rules.refusal(notify.QuietHoursSchema, quiet(1320, 420))).toBeUndefined();
    // A CEL rule's id is its reason.
    expect(rules.refusal(notify.QuietHoursSchema, quiet(600, 600))).toBe("QUIET_HOURS_INVALID");
    // A field's reason, and a single rule's own one.
    expect(rules.refusal(notify.QuietHoursSchema, quiet(0, 1440))).toBe("QUIET_HOURS_INVALID");
    const ids = (ids: string[]) =>
      create(notify.DeleteNotificationsRequestSchema, { notificationIds: ids });
    expect(rules.refusal(notify.DeleteNotificationsRequestSchema, ids([]))).toBe("IDS_REQUIRED");
    expect(rules.refusal(notify.DeleteNotificationsRequestSchema, ids(["nope"]))).toBe(
      "INVALID_ID",
    );
    // An empty ID breaks `string.uuid` as `string.uuid_empty`.
    expect(rules.refusal(notify.DeleteNotificationsRequestSchema, ids([""]))).toBe("INVALID_ID");
    const many = Array.from({ length: 201 }, () => crypto.randomUUID());
    expect(rules.refusal(notify.DeleteNotificationsRequestSchema, ids(many))).toBe("TOO_MANY_IDS");
    expect(requestRules()).toBe(requestRules());
  });
});
