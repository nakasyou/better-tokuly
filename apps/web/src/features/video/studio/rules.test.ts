import * as v from "valibot";
import { describe, expect, it } from "vitest";
import { channelDescriptionRule, channelNameRule, linkTitleRule, linkUrlRule } from "./rules";

const reason = (rule: v.GenericSchema, value: unknown) =>
  v.safeParse(rule, value).issues?.[0]?.message;

describe("the channel rules", () => {
  it("count a name and a description in graphemes after trimming, as the server does", () => {
    expect(reason(channelNameRule, " ゆるゲーム部 ")).toBeUndefined();
    for (const bad of ["   ", "あ".repeat(51), "a\u0007b"])
      expect(reason(channelNameRule, bad), bad).toBe("CHANNEL_NAME_INVALID");
    expect(reason(channelDescriptionRule, "一行目\r\n\t二行目")).toBeUndefined();
    expect(reason(channelDescriptionRule, "あ".repeat(1001))).toBe("CHANNEL_DESCRIPTION_TOO_LONG");
  });

  it("want a titled http(s) link of at most 500 bytes", () => {
    expect(reason(linkTitleRule, "X")).toBeUndefined();
    expect(reason(linkTitleRule, " ")).toBe("CHANNEL_LINKS_INVALID");
    expect(reason(linkUrlRule, "http://example.com/")).toBeUndefined();
    for (const bad of ["example.com", "mailto:a@example.com", "https://"])
      expect(reason(linkUrlRule, bad), bad).toBe("CHANNEL_LINKS_INVALID");
    // 500 characters but more bytes: the server counts bytes.
    const multibyte = `https://example.com/${"あ".repeat(170)}`;
    expect(multibyte.length).toBeLessThan(500);
    expect(reason(linkUrlRule, multibyte)).toBe("CHANNEL_LINKS_INVALID");
  });
});
