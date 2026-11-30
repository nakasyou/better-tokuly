import { describe, expect, it } from "vitest";
import { checkPoll, cleanPollText, POLL_RULES, pollTextLength } from "./poll-rules";

describe("cleanPollText", () => {
  it("makes runs of whitespace one space, as the server does", () => {
    expect(cleanPollText("  たいやき\n と　クレープ ")).toBe("たいやき と クレープ");
  });
});

describe("pollTextLength", () => {
  it("counts what a person sees as characters, not UTF-16 units", () => {
    expect(pollTextLength("👍🏽")).toBe(1);
    expect(pollTextLength("👨‍👩‍👧")).toBe(1);
    expect("👨‍👩‍👧".length).toBeGreaterThan(1);
  });
});

describe("checkPoll", () => {
  it("is ready with a question and two different options", () => {
    const check = checkPoll(" 今日のおやつは？ ", ["たいやき", "", "クレープ"]);
    expect(check).toMatchObject({
      ready: true,
      question: "今日のおやつは？",
      options: ["たいやき", "クレープ"],
    });
    expect(check.optionProblems).toEqual([undefined, undefined, undefined]);
  });

  it("is not ready without a question or with fewer than two options", () => {
    expect(checkPoll("", ["a", "b"]).ready).toBe(false);
    expect(checkPoll("q", ["a", " "]).ready).toBe(false);
  });

  it("refuses more options than the server takes", () => {
    expect(checkPoll("q", ["a", "b", "c", "d", "e", "f"]).ready).toBe(false);
    expect(checkPoll("q", ["a", "b", "c", "d", "e"]).ready).toBe(true);
  });

  it("names an option that repeats an earlier one, cleaned as the server compares them", () => {
    const check = checkPoll("q", ["はい", "いいえ", " はい "]);
    expect(check.optionProblems).toEqual([undefined, undefined, "duplicate"]);
    expect(check.ready).toBe(false);
  });

  it("counts lengths in graphemes: 50 emoji with modifiers fit, 51 do not", () => {
    const emoji = "👍🏽";
    const fits = emoji.repeat(POLL_RULES.maxOption);
    expect(fits.length).toBeGreaterThan(POLL_RULES.maxOption * 2);
    expect(checkPoll("q", [fits, "b"]).ready).toBe(true);
    expect(checkPoll("q", [fits + emoji, "b"]).optionProblems[0]).toBe("tooLong");
    expect(checkPoll("👍🏽".repeat(POLL_RULES.maxQuestion + 1), ["a", "b"]).questionProblem).toBe(
      "tooLong",
    );
  });
});
