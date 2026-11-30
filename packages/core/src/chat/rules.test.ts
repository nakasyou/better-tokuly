import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { GROUP_NAME_MAX, groupMembersRule, groupNameRule } from "./rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the group rules", () => {
  it("take a name of 1–50 characters once trimmed, on one line (content.rs's cases)", () => {
    expect(reason(groupNameRule, " 放課後クラブ ")).toBeUndefined();
    expect(v.parse(groupNameRule, " 放課後クラブ ")).toBe("放課後クラブ");
    expect(reason(groupNameRule, "   ")).toBe("GROUP_NAME_INVALID");
    expect(reason(groupNameRule, "あ".repeat(GROUP_NAME_MAX))).toBeUndefined();
    expect(reason(groupNameRule, "あ".repeat(GROUP_NAME_MAX + 1))).toBe("GROUP_NAME_INVALID");
    expect(reason(groupNameRule, "a\nb")).toBe("GROUP_NAME_INVALID");
  });

  it("count code points and trim as the server does", () => {
    // 👨‍👩‍👧 is five code points: ten of them are 50.
    expect(reason(groupNameRule, "👨‍👩‍👧".repeat(10))).toBeUndefined();
    expect(reason(groupNameRule, `${"👨‍👩‍👧".repeat(10)}a`)).toBe("GROUP_NAME_INVALID");
    // Rust's trim keeps U+FEFF, which is not a control character either.
    expect(v.parse(groupNameRule, "﻿a")).toBe("﻿a");
    expect(v.parse(groupNameRule, "　a　")).toBe("a");
  });

  it("want one member at least, and no more than there is room for", () => {
    expect(reason(groupMembersRule(3), [])).toBe("NO_MEMBERS");
    expect(reason(groupMembersRule(3), [1, 2, 3])).toBeUndefined();
    expect(reason(groupMembersRule(3), [1, 2, 3, 4])).toBe("TOO_MANY_MEMBERS");
    expect(reason(groupMembersRule(0), [1])).toBe("TOO_MANY_MEMBERS");
  });
});
