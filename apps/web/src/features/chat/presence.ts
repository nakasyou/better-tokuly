import type { RealtimeClient } from "@tokuly/realtime";
import { realtime } from "#/lib/realtime";

/** A member who keeps a conversation open repeats that this often; the server forgets after 75 s. */
export const PRESENCE_EVERY_MS = 30_000;

type PresenceClient = Pick<RealtimeClient, "sendConversationPresence" | "onFrame">;

/** conversation → how many screens show it, and how to stop announcing it. */
const shown = new Map<string, { screens: number; stop(): void }>();

/**
 * A screen shows a conversation: the others in it see the viewer has it
 * open ("present") for as long as at least one screen does. The server keeps
 * one presence per conversation and person, so two screens of the same
 * conversation (deck columns) announce it once, and "gone" is said only when
 * the last of them stops. Returns the release.
 */
export function showConversation(
  conversationId: string,
  client: PresenceClient = realtime(),
): () => void {
  const held = shown.get(conversationId);
  if (held) held.screens += 1;
  else {
    const announce = () => client.sendConversationPresence(conversationId, true);
    announce();
    const timer = setInterval(announce, PRESENCE_EVERY_MS);
    // A new connection knows nothing of the old one's signals.
    const offFrame = client.onFrame((frame) => {
      if (frame.body.case === "welcome") announce();
    });
    shown.set(conversationId, {
      screens: 1,
      stop: () => {
        clearInterval(timer);
        offFrame();
        client.sendConversationPresence(conversationId, false);
      },
    });
  }
  let released = false;
  return () => {
    const entry = shown.get(conversationId);
    if (released || !entry) return;
    released = true;
    entry.screens -= 1;
    if (entry.screens > 0) return;
    shown.delete(conversationId);
    entry.stop();
  };
}
