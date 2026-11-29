import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { COMMENT_MAX, commentLength, commentRefusal, commentTextRule } from "./rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the comment rule", () => {
  it("wants words unless a stamp or an image goes with them", () => {
    expect(reason(commentTextRule(false), " \n ")).toBe("COMMENT_EMPTY");
    expect(reason(commentTextRule(true), "")).toBeUndefined();
    expect(reason(commentTextRule(false), "いいね！")).toBeUndefined();
    expect(commentRefusal("", false)).toBe("COMMENT_EMPTY");
    expect(commentRefusal("", true)).toBeUndefined();
  });

  it("counts code points of the text as stored, as the server does", () => {
    // 1000 emoji are 2000 UTF-16 units: `String.length` would refuse what the server takes.
    const emoji = "😺".repeat(COMMENT_MAX);
    expect(emoji.length).toBe(2 * COMMENT_MAX);
    expect(reason(commentTextRule(false), emoji)).toBeUndefined();
    expect(reason(commentTextRule(false), `${emoji}!`)).toBe("COMMENT_TOO_LONG");
    // Surrounding space and control characters are not stored, so they do not count.
    expect(commentLength(`  ${"a".repeat(COMMENT_MAX)}\u0007  `)).toBe(COMMENT_MAX);
  });
});
