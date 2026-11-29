import { describe, expect, it } from "vitest";
import { fold } from "./fold";
import table from "./folding.json";

describe("fold", () => {
  // The same table the server's fold is tested with (backend/crates/core/src/text.rs).
  it.each(table.cases as [string, string][])("folds %j to %j", (text, folded) => {
    expect(fold(text)).toBe(folded);
  });
});
