import { afterEach, describe, expect, it, vi } from "vitest";
import { PRESENCE_EVERY_MS, showConversation } from "./presence";

function fakeClient() {
  const sent: [string, boolean][] = [];
  return {
    sent,
    sendConversationPresence: (conversationId: string, present: boolean) =>
      void sent.push([conversationId, present]),
    onFrame: () => () => {},
  };
}

afterEach(() => vi.useRealTimers());

describe("having a conversation open", () => {
  it("is said once for two screens of it, and gone only when the last one leaves", () => {
    const client = fakeClient();
    // The same conversation in two deck columns.
    const left = showConversation("c1", client);
    const right = showConversation("c1", client);
    expect(client.sent).toEqual([["c1", true]]);

    // One column scrolls away: the other still has it open.
    right();
    right();
    expect(client.sent).toEqual([["c1", true]]);

    left();
    expect(client.sent).toEqual([
      ["c1", true],
      ["c1", false],
    ]);
  });

  it("is repeated while open, and not after", () => {
    vi.useFakeTimers();
    const client = fakeClient();
    const release = showConversation("c2", client);
    vi.advanceTimersByTime(PRESENCE_EVERY_MS * 2);
    expect(client.sent.filter(([, present]) => present)).toHaveLength(3);
    release();
    vi.advanceTimersByTime(PRESENCE_EVERY_MS * 2);
    expect(client.sent.at(-1)).toEqual(["c2", false]);
    expect(client.sent).toHaveLength(4);
  });
});
