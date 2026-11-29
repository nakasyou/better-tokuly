import type { QueryClient } from "@tanstack/query-core";
import type { chat } from "@tokuly/api";
import type { ClientSource } from "../query";
import { chatKeys } from "./keys";
import { adjustUnread, storeUnread, type Unread, unreadOf } from "./unread";

/** How long after the last realtime adjustment the totals are checked against the server. */
const SETTLE_MS = 1500;
/** How long a screen reading a conversation has to mark what arrived read, before the server's count stands. */
const READ_GRACE_MS = 5000;

/**
 * Chat's unread totals as one app keeps them: answers from the server and
 * adjustments for realtime events, without one undoing the other.
 *
 * An answer reflects the moment it was asked: one asked before an adjustment
 * may predate the message behind it, and replacing the adjusted totals with
 * it would lose that message. So every request that carries totals takes
 * `version()` first and hands it to `apply`. Each app holds one of these.
 *
 * A message that arrives in a conversation being read on screen is not
 * unread here, but the server counts it until that screen has marked it read
 * (a moment later). Totals the server answers in between would bring it back
 * for that moment: they are set aside, and read again once the screen has
 * marked it (`awaitRead`, `markedRead`).
 */
export class UnreadTotals {
  private adjustments = 0;
  private settling: ReturnType<typeof setTimeout> | undefined;
  /** conversation → the newest message being read there that the server may still count. */
  private unmarked = new Map<string, bigint>();
  /** Conversations whose screen let the grace run out: they hold nothing off until one is marked read. */
  private overdue = new Set<string>();
  private setAside = false;
  private grace: ReturnType<typeof setTimeout> | undefined;

  /** Taken before asking the server for anything that carries unread totals. */
  version(): number {
    return this.adjustments;
  }

  /**
   * Stores the totals the server just reported (list, mark-read and count
   * responses carry them). When realtime events adjusted the totals since
   * `askedAt`, the answer may be older than what is held: they are read again instead.
   */
  apply(queryClient: QueryClient, unread: chat.UnreadCounts | undefined, askedAt: number): void {
    if (!unread) return;
    if (this.unmarked.size > 0) {
      this.setAside = true;
      return;
    }
    if (askedAt !== this.adjustments) {
      this.refresh(queryClient);
      return;
    }
    storeUnread(queryClient, unread);
  }

  /**
   * Adjusts the totals for something that just happened (a realtime event),
   * at once. An event can trail an answer that already counted its message
   * (the answer was stored first, so the version cannot tell), so once events
   * quiet down the server's totals settle it.
   */
  adjust(queryClient: QueryClient, change: (unread: Unread) => Unread): void {
    if (!adjustUnread(queryClient, change)) return;
    this.adjustments += 1;
    clearTimeout(this.settling);
    this.settling = setTimeout(() => this.refresh(queryClient), SETTLE_MS);
  }

  refresh(queryClient: QueryClient): void {
    void queryClient.invalidateQueries({ queryKey: chatKeys.unread, exact: true });
  }

  /**
   * A message (`seq`) arrived in a conversation being read on screen: until
   * the screen has marked it read, the server's totals are set aside. A screen
   * that goes before it does leaves it unread, as the server says: after
   * `READ_GRACE_MS` its totals stand again. The grace runs from the first
   * message waiting, not the last; and a conversation whose screen let it
   * run out holds nothing off again until it marks something read. So
   * messages that keep coming to a screen that never marks them read (its
   * mark-read fails) cannot hold the server's totals off for longer.
   */
  awaitRead(queryClient: QueryClient, conversationId: string, seq: bigint): void {
    if (this.overdue.has(conversationId)) return;
    if ((this.unmarked.get(conversationId) ?? -1n) < seq) this.unmarked.set(conversationId, seq);
    this.grace ??= setTimeout(() => {
      this.grace = undefined;
      for (const late of this.unmarked.keys()) this.overdue.add(late);
      this.unmarked.clear();
      this.release(queryClient);
    }, READ_GRACE_MS);
  }

  /** The server has the viewer's read position in a conversation at `readSeq` (a mark-read answer, a read receipt). */
  markedRead(queryClient: QueryClient, conversationId: string, readSeq: bigint): void {
    this.overdue.delete(conversationId);
    const waiting = this.unmarked.get(conversationId);
    if (waiting === undefined || waiting > readSeq) return;
    this.unmarked.delete(conversationId);
    this.release(queryClient);
  }

  /** Once nothing waits to be marked read, totals that were set aside are read again. */
  private release(queryClient: QueryClient): void {
    if (this.unmarked.size > 0) return;
    clearTimeout(this.grace);
    this.grace = undefined;
    if (!this.setAside) return;
    this.setAside = false;
    this.refresh(queryClient);
  }

  /** Stops the pending checks (the account left). */
  dispose(): void {
    clearTimeout(this.settling);
    clearTimeout(this.grace);
    this.grace = undefined;
    this.unmarked.clear();
    this.overdue.clear();
    this.setAside = false;
  }

  /** The totals: fetched once, then kept current by responses and realtime events. */
  query(queryClient: QueryClient, client: ClientSource<typeof chat.ConversationService>) {
    return {
      queryKey: chatKeys.unread,
      queryFn: async (): Promise<Unread> => {
        const askedAt = this.adjustments;
        const fresh = unreadOf((await client().getUnreadCounts({})).unread);
        const held = queryClient.getQueryData<Unread>(chatKeys.unread);
        if (held && this.unmarked.size > 0) {
          // It may count a message being read on screen: kept aside until that is marked read.
          this.setAside = true;
          return held;
        }
        if (askedAt === this.adjustments || !held) return fresh;
        // A message arrived while this was asked: keep what counts it and ask once more.
        setTimeout(() => this.refresh(queryClient));
        return held;
      },
      staleTime: Number.POSITIVE_INFINITY,
    };
  }
}
