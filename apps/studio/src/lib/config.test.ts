import { describe, expect, it } from "vitest";
import { onServer, SERVER_URL } from "./config";

describe("onServer", () => {
  it("takes the chosen server's pages", () => {
    expect(onServer(`${SERVER_URL}/overlay/abc`)).toBe(true);
  });

  it("refuses another origin, even one that starts the same", () => {
    expect(onServer("https://elsewhere.example/overlay/abc")).toBe(false);
    expect(onServer(`${SERVER_URL}.elsewhere.example/overlay/abc`)).toBe(false);
  });

  it("refuses what is not a URL", () => {
    expect(onServer("")).toBe(false);
    expect(onServer("/overlay/abc")).toBe(false);
  });
});
