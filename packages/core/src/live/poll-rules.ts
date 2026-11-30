import { graphemes } from "../format/graphemes";

/**
 * What a poll may be made of, as the server checks it (`polls::validate` in
 * the live crate; `POLL_INVALID` otherwise). Lengths are in graphemes (an
 * emoji with its modifiers is one) after runs of whitespace become one space.
 */
export const POLL_RULES = {
  maxQuestion: 100,
  maxOption: 50,
  minOptions: 2,
  maxOptions: 5,
  minDurationSeconds: 15,
  maxDurationSeconds: 1800,
} as const;

/** What is wrong with one field of a poll being written. */
export type PollProblem = "tooLong" | "duplicate";

export interface PollCheck {
  /** The question, cleaned as the server keeps it. */
  question: string;
  /** The options to send: the rows that are not empty, cleaned, in order. */
  options: string[];
  questionProblem?: PollProblem;
  /** One entry per row as typed (empty rows have none; they are not sent). */
  optionProblems: (PollProblem | undefined)[];
  /** Whether the server will take it: a question, 2 to 5 options, nothing wrong. */
  ready: boolean;
}

/** Runs of whitespace (line breaks and full-width spaces too) as one space, none at the ends. */
export function cleanPollText(text: string): string {
  return text.split(/\s+/u).filter(Boolean).join(" ");
}

/** The length the server counts. */
export function pollTextLength(text: string): number {
  return graphemes(cleanPollText(text)).length;
}

/**
 * Checks a poll as it is being written: the question and the option rows
 * as typed. Says what is wrong per field, before anything is sent.
 */
export function checkPoll(question: string, rows: readonly string[]): PollCheck {
  const cleanQuestion = cleanPollText(question);
  const questionProblem =
    graphemes(cleanQuestion).length > POLL_RULES.maxQuestion ? "tooLong" : undefined;
  const seen = new Set<string>();
  const options: string[] = [];
  const optionProblems = rows.map((row): PollProblem | undefined => {
    const option = cleanPollText(row);
    if (!option) return undefined;
    if (graphemes(option).length > POLL_RULES.maxOption) return "tooLong";
    // The server compares the cleaned texts; the first of two equal rows is the one kept.
    if (seen.has(option)) return "duplicate";
    seen.add(option);
    options.push(option);
    return undefined;
  });
  const ready =
    cleanQuestion !== "" &&
    !questionProblem &&
    optionProblems.every((problem) => problem === undefined) &&
    options.length >= POLL_RULES.minOptions &&
    options.length <= POLL_RULES.maxOptions;
  return { question: cleanQuestion, options, questionProblem, optionProblems, ready };
}
