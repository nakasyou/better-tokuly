import type { DescMessage, MessageShape } from "@bufbuild/protobuf";
import { QueryClient } from "@tanstack/query-core";
import { chat, create, fromDate, type MessageInitShape } from "@tokuly/api";
import { afterEach, describe, expect, it, vi } from "vitest";
import { journal } from "../query";
import {
  findInLists,
  type ListData,
  type ListPage,
  putAnswer,
  readConversation,
} from "./conversation-cache";
import { applyChatEvent, type ChatSync } from "./events";
import { chatKeys } from "./keys";
import { MessagePager } from "./pager";
import type { Timeline } from "./timeline";
import { UnreadTotals } from "./totals";
import { NO_UNREAD, type Unread } from "./unread";

const ME = "me";

function make<Schema extends DescMessage>(
  schema: Schema,
  base: MessageInitShape<Schema>,
  extra?: MessageInitShape<Schema>,
): MessageShape<Schema> {
  return create(schema, { ...(base as object), ...(extra as object) } as MessageInitShape<Schema>);
}

/** Nothing is fetched: the cases hold everything they need. */
const sync: ChatSync = {
  totals: new UnreadTotals(),
  pager: new MessagePager(() => Promise.reject(new Error("offline"))),
  fetchConversation: () => Promise.resolve(),
};
afterEach(() => sync.totals.dispose());
const user = (id: string) => ({ id, handle: id, displayName: id });

function conversation(
  id: string,
  viewer: MessageInitShape<typeof chat.ViewerStateSchema> = {},
  extra: MessageInitShape<typeof chat.ConversationSchema> = {},
): chat.Conversation {
  return make(
    chat.ConversationSchema,
    {
      id,
      kind: chat.ConversationKind.DIRECT,
      members: [user(ME), user("aoi")],
      lastSeq: 2n,
      lastActivityAt: fromDate(new Date(2026, 10, 3, 10)),
      viewer: make(
        chat.ViewerStateSchema,
        { requestState: chat.RequestState.ACCEPTED, readSeq: 2n },
        viewer,
      ),
    },
    extra,
  );
}

function message(
  seq: number,
  sender: string,
  extra: MessageInitShape<typeof chat.MessageSchema> = {},
): chat.Message {
  return make(
    chat.MessageSchema,
    {
      id: `m${seq}`,
      conversationId: "c1",
      seq: BigInt(seq),
      sender: user(sender),
      kind: chat.MessageKind.TEXT,
      text: `text ${seq}`,
      createdAt: fromDate(new Date(2026, 10, 3, 10, seq)),
    },
    extra,
  );
}

/** A client holding an inbox with the given conversations and a timeline of "c1" at the live end. */
function client(conversations: chat.Conversation[], unread: Unread = NO_UNREAD): QueryClient {
  const queryClient = new QueryClient();
  queryClient.setQueryData(chatKeys.list("inbox"), {
    pages: [{ conversations, nextCursor: "" } satisfies ListPage],
    pageParams: [""],
  });
  queryClient.setQueryData(chatKeys.unread, unread);
  queryClient.setQueryData<Timeline>(chatKeys.timeline("c1"), {
    messages: [message(1, "aoi"), message(2, ME)],
    olderCursor: "",
    hasOlder: false,
    newerCursor: "",
    hasNewer: false,
  });
  return queryClient;
}

const created = (item: chat.Message): chat.ChatEvent["event"] => ({
  case: "messageCreated",
  value: create(chat.MessageCreatedSchema, { message: item }),
});
const context = { myId: ME, readingIds: [] };
const unreadOf = (queryClient: QueryClient) => queryClient.getQueryData<Unread>(chatKeys.unread);
const timelineOf = (queryClient: QueryClient) =>
  queryClient
    .getQueryData<Timeline>(chatKeys.timeline("c1"))
    ?.messages.map((item) => Number(item.seq));

describe("chat events", () => {
  it("adds a message from someone else to the conversation, its preview and the unread counts", () => {
    const queryClient = client([conversation("c1")]);
    applyChatEvent(queryClient, created(message(3, "aoi", { text: "おはよ" })), context, sync);

    expect(timelineOf(queryClient)).toEqual([1, 2, 3]);
    const held = readConversation(queryClient, "c1");
    expect(held?.lastMessage?.text).toBe("おはよ");
    expect(held?.lastSeq).toBe(3n);
    expect(held?.viewer?.unreadCount).toBe(1);
    expect(unreadOf(queryClient)).toMatchObject({ badge: 1, unreadConversations: 1 });

    // A second one: one more message, still one conversation with unread messages.
    applyChatEvent(queryClient, created(message(4, "aoi")), context, sync);
    expect(unreadOf(queryClient)).toMatchObject({ badge: 2, unreadConversations: 1 });
  });

  it("keeps a count that an answer asked for before the message would undo, and asks again", () => {
    const queryClient = client([conversation("c1")]);
    const askedAt = sync.totals.version();
    // The message arrives while a list (or a mark-read) is on its way back…
    applyChatEvent(queryClient, created(message(3, "aoi")), context, sync);
    // …and the answer, counted before the message, says there is nothing unread.
    const unread = create(chat.UnreadCountsSchema, { badge: 0 });
    sync.totals.apply(queryClient, unread, askedAt);
    expect(unreadOf(queryClient)).toMatchObject({ badge: 1 });
    expect(queryClient.getQueryState(chatKeys.unread)?.isInvalidated).toBe(true);

    // An answer asked for after the message is the truth.
    sync.totals.apply(
      queryClient,
      create(chat.UnreadCountsSchema, { badge: 5 }),
      sync.totals.version(),
    );
    expect(unreadOf(queryClient)).toMatchObject({ badge: 5 });
  });

  it("does not count a message twice when it is announced twice", () => {
    const queryClient = client([conversation("c1")]);
    applyChatEvent(queryClient, created(message(3, "aoi")), context, sync);
    applyChatEvent(queryClient, created(message(3, "aoi")), context, sync);
    expect(timelineOf(queryClient)).toEqual([1, 2, 3]);
    expect(unreadOf(queryClient)?.badge).toBe(1);
  });

  it("counts nothing as unread in the conversation that is being read", () => {
    const queryClient = client([conversation("c1")]);
    applyChatEvent(queryClient, created(message(3, "aoi")), { myId: ME, readingIds: ["c1"] }, sync);
    expect(timelineOf(queryClient)).toEqual([1, 2, 3]);
    expect(readConversation(queryClient, "c1")?.viewer?.unreadCount).toBe(0);
    expect(unreadOf(queryClient)?.badge).toBe(0);
  });

  it("counts nothing as unread in any of the conversations being read side by side", () => {
    const queryClient = client([conversation("c1"), conversation("c2")]);
    const both = { myId: ME, readingIds: ["c1", "c2"] };
    applyChatEvent(queryClient, created(message(3, "aoi", { conversationId: "c2" })), both, sync);
    applyChatEvent(queryClient, created(message(3, "aoi")), both, sync);
    expect(readConversation(queryClient, "c1")?.viewer?.unreadCount).toBe(0);
    expect(readConversation(queryClient, "c2")?.viewer?.unreadCount).toBe(0);
    expect(unreadOf(queryClient)?.badge).toBe(0);
  });

  it("keeps a muted conversation out of the badge but still counts its unread messages", () => {
    const queryClient = client([conversation("c1", { muted: true })]);
    applyChatEvent(queryClient, created(message(3, "aoi")), context, sync);
    expect(readConversation(queryClient, "c1")?.viewer?.unreadCount).toBe(1);
    expect(unreadOf(queryClient)).toMatchObject({ badge: 0, unreadConversations: 1 });
  });

  it("notes a mention of the viewer", () => {
    const queryClient = client([conversation("c1")]);
    applyChatEvent(
      queryClient,
      created(message(3, "aoi", { mentions: [{ handle: ME, user: user(ME) }] })),
      context,
      sync,
    );
    expect(readConversation(queryClient, "c1")?.viewer?.unreadMentionCount).toBe(1);
  });

  it("treats the viewer's own message (sent from another device) as read, not unread", () => {
    const queryClient = client([conversation("c1", { unreadCount: 0 })]);
    applyChatEvent(queryClient, created(message(3, ME)), context, sync);
    const viewer = readConversation(queryClient, "c1")?.viewer;
    expect(viewer?.unreadCount).toBe(0);
    expect(viewer?.readSeq).toBe(3n);
    expect(unreadOf(queryClient)?.badge).toBe(0);
  });

  it("does not count system notices as unread", () => {
    const queryClient = client([conversation("c1")]);
    applyChatEvent(
      queryClient,
      created(message(3, "aoi", { kind: chat.MessageKind.SYSTEM, sender: undefined })),
      context,
      sync,
    );
    expect(readConversation(queryClient, "c1")?.viewer?.unreadCount).toBe(0);
  });

  it("replaces an edited or deleted message, also in the list preview", () => {
    const queryClient = client([conversation("c1", {}, { lastMessage: message(2, ME) })]);
    const event: chat.ChatEvent["event"] = {
      case: "messageUpdated",
      value: create(chat.MessageUpdatedSchema, {
        message: message(2, ME, { text: "", deleted: true }),
        reason: chat.MessageUpdateReason.DELETED,
      }),
    };
    applyChatEvent(queryClient, event, context, sync);
    expect(queryClient.getQueryData<Timeline>(chatKeys.timeline("c1"))?.messages[1]?.deleted).toBe(
      true,
    );
    expect(readConversation(queryClient, "c1")?.lastMessage?.deleted).toBe(true);
  });

  it("tracks reactions, telling the viewer's own apart", () => {
    const queryClient = client([conversation("c1")]);
    const change = (userId: string, added: boolean, count: number): chat.ChatEvent["event"] => ({
      case: "reactionChanged",
      value: create(chat.ReactionChangedSchema, {
        conversationId: "c1",
        messageId: "m1",
        emoji: "❤️",
        userId,
        added,
        count,
      }),
    });
    applyChatEvent(queryClient, change("aoi", true, 1), context, sync);
    applyChatEvent(queryClient, change(ME, true, 2), context, sync);
    const reactions = () =>
      queryClient
        .getQueryData<Timeline>(chatKeys.timeline("c1"))
        ?.messages[0]?.reactions.map((reaction) => [reaction.count, reaction.reactedByMe]);
    expect(reactions()).toEqual([[2, true]]);
    applyChatEvent(queryClient, change("aoi", false, 1), context, sync);
    expect(reactions()).toEqual([[1, true]]);
  });

  it("clears the viewer's counts when they read elsewhere", () => {
    const queryClient = client([
      conversation("c1", { unreadCount: 2, readSeq: 2n }, { lastSeq: 4n }),
    ]);
    const read = (userId: string, readSeq: bigint): chat.ChatEvent["event"] => ({
      case: "readReceipt",
      value: create(chat.ReadReceiptChangedSchema, { conversationId: "c1", userId, readSeq }),
    });

    // Someone else's cursor is live state of the app: the cache is not touched.
    applyChatEvent(queryClient, read("aoi", 4n), context, sync);
    expect(readConversation(queryClient, "c1")?.viewer?.unreadCount).toBe(2);

    applyChatEvent(queryClient, read(ME, 4n), context, sync);
    expect(readConversation(queryClient, "c1")?.viewer).toMatchObject({
      unreadCount: 0,
      readSeq: 4n,
    });
  });

  it("keeps the viewer's own state when only the shared part of a conversation changed", () => {
    const queryClient = client([
      conversation(
        "c1",
        { unreadCount: 3, pinned: true },
        { kind: chat.ConversationKind.GROUP, name: "old", lastMessage: message(2, ME) },
      ),
    ]);
    const renamed = create(chat.ConversationSchema, {
      id: "c1",
      kind: chat.ConversationKind.GROUP,
      name: "new",
      lastSeq: 2n,
      lastActivityAt: fromDate(new Date(2026, 10, 3, 10)),
    });
    applyChatEvent(
      queryClient,
      {
        case: "conversationUpdated",
        value: create(chat.ConversationUpdatedSchema, { conversation: renamed }),
      },
      context,
      sync,
    );
    const held = readConversation(queryClient, "c1");
    expect(held?.name).toBe("new");
    expect(held?.viewer).toMatchObject({ unreadCount: 3, pinned: true });
    expect(held?.lastMessage?.id).toBe("m2");
  });

  it("forgets a conversation that left the viewer's lists", () => {
    const queryClient = client([conversation("c1"), conversation("c2")]);
    applyChatEvent(
      queryClient,
      {
        case: "conversationRemoved",
        value: create(chat.ConversationRemovedSchema, {
          conversationId: "c1",
          reason: chat.ConversationRemovalReason.LEFT,
        }),
      },
      context,
      sync,
    );
    expect(readConversation(queryClient, "c1")).toBeUndefined();
    expect(readConversation(queryClient, "c2")).toBeDefined();
    expect(queryClient.getQueryData(chatKeys.timeline("c1"))).toBeUndefined();
  });

  it("marks the conversation of a call that is ringing, and clears it once the call ended", () => {
    const queryClient = client([conversation("c1")]);
    const call = (state: chat.CallState): chat.ChatEvent["event"] => ({
      case: "call",
      value: create(chat.CallChangedSchema, {
        call: { id: "call1", conversationId: "c1", state, startedBy: user("aoi") },
      }),
    });
    applyChatEvent(queryClient, call(chat.CallState.RINGING), context, sync);
    expect(readConversation(queryClient, "c1")?.activeCallId).toBe("call1");
    applyChatEvent(queryClient, call(chat.CallState.ENDED), context, sync);
    expect(readConversation(queryClient, "c1")?.activeCallId).toBe("");
  });
});

// ───────────────────────────── Reads made before a change ─────────────────────────────

/**
 * The inbox read again (a Welcome) through the journal, answered by the test:
 * `answer` hands out what the server said when the read was made.
 */
function readingInbox(queryClient: QueryClient) {
  let answer: (conversations: chat.Conversation[]) => void = () => {};
  const read = queryClient.fetchInfiniteQuery({
    queryKey: chatKeys.list("inbox"),
    queryFn: () =>
      new Promise<ListPage>((resolve) => {
        answer = (conversations) => resolve({ conversations, nextCursor: "" });
      }),
    persister: journal,
    initialPageParam: "",
    getNextPageParam: () => undefined,
    staleTime: 0,
  });
  return {
    answer: async (conversations: chat.Conversation[]) => {
      await Promise.resolve();
      answer(conversations);
      await read;
    },
  };
}

const removed = (conversationId: string): chat.ChatEvent["event"] => ({
  case: "conversationRemoved",
  value: create(chat.ConversationRemovedSchema, {
    conversationId,
    reason: chat.ConversationRemovalReason.REMOVED,
  }),
});
const inbox = (queryClient: QueryClient) =>
  queryClient
    .getQueryData<ListData>(chatKeys.list("inbox"))
    ?.pages.flatMap((page) => page.conversations.map((item) => item.id));

describe("a read made before a change", () => {
  it("does not bring back a conversation the viewer was removed from", async () => {
    const queryClient = client([conversation("c1"), conversation("c2")]);
    const reading = readingInbox(queryClient);
    applyChatEvent(queryClient, removed("c1"), context, sync);
    expect(inbox(queryClient)).toEqual(["c2"]);
    // The list was read before the removal.
    await reading.answer([conversation("c1"), conversation("c2")]);
    expect(inbox(queryClient)).toEqual(["c2"]);
  });

  it("does not bring back a conversation hidden on another device", async () => {
    const queryClient = client([conversation("c1"), conversation("c2")]);
    const reading = readingInbox(queryClient);
    applyChatEvent(
      queryClient,
      {
        case: "conversationUpdated",
        value: create(chat.ConversationUpdatedSchema, {
          conversation: conversation("c1", { hidden: true }),
        }),
      },
      context,
      sync,
    );
    await reading.answer([conversation("c1"), conversation("c2")]);
    expect(inbox(queryClient)).toEqual(["c2"]);
  });

  it("does not put back a conversation fetched on its own before it was left", async () => {
    const queryClient = client([conversation("c1"), conversation("c2")]);
    let answer: (conversation: chat.Conversation) => void = () => {};
    const fetching = putAnswer(queryClient, "c1", async () => ({
      conversation: await new Promise<chat.Conversation>((resolve) => (answer = resolve)),
    }));
    applyChatEvent(queryClient, removed("c1"), context, sync);
    answer(conversation("c1"));
    await fetching;
    expect(inbox(queryClient)).toEqual(["c2"]);
    expect(findInLists(queryClient, "c1")).toBeUndefined();
  });

  it("keeps a row's preview and unread count from a message pushed while the list was read", async () => {
    const queryClient = client([conversation("c1")]);
    const reading = readingInbox(queryClient);
    applyChatEvent(queryClient, created(message(3, "aoi", { text: "いまどこ？" })), context, sync);
    // Read before the message…
    await reading.answer([conversation("c1")]);
    const row = findInLists(queryClient, "c1");
    expect(row?.lastMessage?.text).toBe("いまどこ？");
    expect(row?.viewer?.unreadCount).toBe(1);

    // …or after it: the answer has it counted already, and it is not counted twice.
    const again = readingInbox(queryClient);
    applyChatEvent(queryClient, created(message(4, "aoi")), context, sync);
    await again.answer([
      conversation("c1", { unreadCount: 2 }, { lastSeq: 4n, lastMessage: message(4, "aoi") }),
    ]);
    expect(findInLists(queryClient, "c1")?.viewer?.unreadCount).toBe(2);
  });
});

describe("the server's totals while a conversation is being read", () => {
  const reading = { myId: ME, readingIds: ["c1"] };
  const counting = (badge: number) =>
    create(chat.UnreadCountsSchema, { badge, unreadConversations: badge });
  const invalidated = (queryClient: QueryClient) =>
    queryClient.getQueryState(chatKeys.unread)?.isInvalidated ?? false;

  it("sets aside an answer that still counts what the screen is about to mark read, and asks again once it has", () => {
    const queryClient = client([conversation("c1"), conversation("c2")]);
    applyChatEvent(queryClient, created(message(3, "aoi")), reading, sync);
    // Another screen's mark-read answers: the server still counts c1's new message.
    sync.totals.markedRead(queryClient, "c2", 5n);
    sync.totals.apply(queryClient, counting(1), sync.totals.version());
    expect(unreadOf(queryClient)?.badge).toBe(0);
    expect(invalidated(queryClient)).toBe(false);

    // c1's screen has marked it: the totals are asked for again, and stand from then on.
    sync.totals.markedRead(queryClient, "c1", 3n);
    expect(invalidated(queryClient)).toBe(true);
    sync.totals.apply(queryClient, counting(0), sync.totals.version());
    expect(unreadOf(queryClient)?.badge).toBe(0);
  });

  it("lets the server's count stand when the screen went without marking it read", () => {
    vi.useFakeTimers();
    try {
      const queryClient = client([conversation("c1")]);
      applyChatEvent(queryClient, created(message(3, "aoi")), reading, sync);
      sync.totals.apply(queryClient, counting(1), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(0);
      vi.advanceTimersByTime(5_000);
      expect(invalidated(queryClient)).toBe(true);
      sync.totals.apply(queryClient, counting(1), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("lets the server's count stand after the grace even while messages keep coming, until the screen marks one read", () => {
    vi.useFakeTimers();
    try {
      const queryClient = client([conversation("c1")]);
      // A busy conversation on a screen that never manages to mark it read (its mark-read fails).
      let seq = 3;
      const arrives = () =>
        applyChatEvent(queryClient, created(message(seq++, "aoi")), reading, sync);
      arrives();
      vi.advanceTimersByTime(5_000);
      // A message comes in before the server has answered again: the answer stands all the same.
      arrives();
      sync.totals.apply(queryClient, counting(2), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(2);
      arrives();
      sync.totals.apply(queryClient, counting(3), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(3);

      // Once the screen marks it read, what arrives next is held off again.
      sync.totals.markedRead(queryClient, "c1", BigInt(seq - 1));
      arrives();
      sync.totals.apply(queryClient, counting(1), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(3);
    } finally {
      sync.totals.dispose();
      vi.useRealTimers();
    }
  });

  it("holds the server's totals off for no longer than the grace, however many messages keep coming", () => {
    vi.useFakeTimers();
    try {
      const queryClient = client([conversation("c1")]);
      // A screen that never manages to mark them read (its mark-read fails).
      applyChatEvent(queryClient, created(message(3, "aoi")), reading, sync);
      sync.totals.apply(queryClient, counting(2), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(0);
      vi.advanceTimersByTime(4_000);
      applyChatEvent(queryClient, created(message(4, "aoi")), reading, sync);
      vi.advanceTimersByTime(1_000);
      expect(invalidated(queryClient)).toBe(true);
      sync.totals.apply(queryClient, counting(2), sync.totals.version());
      expect(unreadOf(queryClient)?.badge).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });
});
