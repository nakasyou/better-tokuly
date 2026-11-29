import { describe, expect, it } from "vitest";
import {
  DEFAULT_WIDTH,
  EMPTY_LAYOUT,
  FIRST_COLUMNS,
  layoutForAccount,
  layoutFromAccount,
  MAX_COLUMNS,
  MAX_WIDTH,
  MIN_WIDTH,
  parseLayout,
  withColumn,
  withColumnAt,
  withColumnMoved,
  withDeckOff,
  withDeckOn,
  withOrder,
  withoutColumn,
  withTitle,
  withWidth,
} from "./layout";

const deck = (...kinds: string[]) =>
  kinds.reduce((layout, kind) => withColumn(layout, { kind }, kind), {
    ...EMPTY_LAYOUT,
    enabled: true,
  });
const kinds = (layout: { columns: { kind: string }[] }) => layout.columns.map((c) => c.kind);

describe("turning the deck on and off", () => {
  it("starts a first deck with the first columns, and keeps the columns when off", () => {
    const on = withDeckOn(EMPTY_LAYOUT);
    expect(on.enabled).toBe(true);
    expect(kinds(on)).toEqual([...FIRST_COLUMNS]);
    const off = withDeckOff(on);
    expect(off.enabled).toBe(false);
    expect(withDeckOn(off).columns).toEqual(on.columns);
  });
});

describe("adding and removing", () => {
  it("adds at the right end, at the default width", () => {
    const layout = withColumn(deck("a"), { kind: "b", params: { listId: "1" }, title: "Friends" });
    expect(kinds(layout)).toEqual(["a", "b"]);
    expect(layout.columns[1]).toMatchObject({
      params: { listId: "1" },
      title: "Friends",
      width: DEFAULT_WIDTH,
    });
  });

  it("stops at the most columns a deck holds", () => {
    const full = deck(...Array.from({ length: MAX_COLUMNS }, (_, index) => `k${index}`));
    expect(withColumn(full, { kind: "more" })).toBe(full);
  });

  it("puts a removed column back where it was", () => {
    const layout = deck("a", "b", "c");
    const removed = layout.columns[1]!;
    const without = withoutColumn(layout, "b");
    expect(kinds(without)).toEqual(["a", "c"]);
    expect(withColumnAt(without, removed, 1)).toEqual(layout);
    // Twice is still once.
    expect(withColumnAt(layout, removed, 1)).toBe(layout);
  });
});

describe("reordering", () => {
  it("moves a column by places, stopping at either end", () => {
    const layout = deck("a", "b", "c");
    expect(kinds(withColumnMoved(layout, "a", 1))).toEqual(["b", "a", "c"]);
    expect(kinds(withColumnMoved(layout, "c", -5))).toEqual(["c", "a", "b"]);
    expect(withColumnMoved(layout, "a", -1)).toBe(layout);
    expect(withColumnMoved(layout, "missing", 1)).toBe(layout);
  });

  it("takes a dragged order, keeping columns it was not told about", () => {
    expect(kinds(withOrder(deck("a", "b", "c"), ["c", "a", "x"]))).toEqual(["c", "a", "b"]);
  });
});

describe("width and title", () => {
  it("keeps the width between the limits", () => {
    const layout = deck("a");
    expect(withWidth(layout, "a", 10).columns[0]?.width).toBe(MIN_WIDTH);
    expect(withWidth(layout, "a", 5000).columns[0]?.width).toBe(MAX_WIDTH);
    expect(withWidth(layout, "a", DEFAULT_WIDTH)).toBe(layout);
  });

  it("renames only when the name changed", () => {
    const layout = deck("a");
    const renamed = withTitle(layout, "a", "#tokuly");
    expect(renamed.columns[0]?.title).toBe("#tokuly");
    expect(withTitle(renamed, "a", "#tokuly")).toBe(renamed);
  });
});

describe("parseLayout", () => {
  it("reads back what was stored", () => {
    const layout = withWidth(deck("a", "b"), "b", 480);
    expect(parseLayout(JSON.stringify(layout))).toEqual(layout);
  });

  it("starts empty from nothing or from something that is not a layout", () => {
    expect(parseLayout(null)).toEqual(EMPTY_LAYOUT);
    expect(parseLayout("{oops")).toEqual(EMPTY_LAYOUT);
    expect(parseLayout("42")).toEqual(EMPTY_LAYOUT);
  });

  it("leaves out what is not a valid column", () => {
    const stored = JSON.stringify({
      enabled: true,
      columns: [
        { id: "a", kind: "notes-home", params: { tag: "x", bad: 1 }, title: 3, width: 9999 },
        { id: "a", kind: "duplicate" },
        { kind: "no-id" },
        "nonsense",
      ],
    });
    expect(parseLayout(stored)).toEqual({
      enabled: true,
      columns: [{ id: "a", kind: "notes-home", params: { tag: "x" }, title: "", width: MAX_WIDTH }],
    });
  });
});

describe("the layout the account keeps", () => {
  it("goes there and comes back as it was", () => {
    const layout = withColumn(withDeckOn(EMPTY_LAYOUT), {
      kind: "notes-hashtag",
      params: { tag: "tokuly" },
      title: "#tokuly",
    });
    expect(layoutFromAccount(layoutForAccount(layout))).toEqual(layout);
  });

  it("keeps a title within what the account takes (100 characters)", () => {
    const column = {
      id: "a",
      kind: "notes-hashtag",
      params: {},
      title: "🐱".repeat(150),
      width: 360,
    };
    const deck = layoutForAccount({ enabled: true, columns: [column] });
    expect(deck.columns[0]?.title).toBe("🐱".repeat(100));
  });

  it("is read with the same care as a stored one", () => {
    const column = { id: "a", kind: "notes-home", params: {}, title: "", width: 9999 };
    const deck = layoutForAccount({ enabled: true, columns: [column, { ...column, width: 300 }] });
    expect(layoutFromAccount(deck).columns).toEqual([{ ...column, width: MAX_WIDTH }]);
  });
});
