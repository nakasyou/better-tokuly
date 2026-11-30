import { type QueryClient, useQuery, useQueryClient } from "@tanstack/react-query";
import { live } from "@tokuly/api";
import { LiveChats, liveKeys, liveQueries, patchStream, refreshStream } from "@tokuly/core/live";
import { reread } from "@tokuly/core/query";
import { useEffect } from "react";
import { analyticsClient, chatClient, friendClient } from "#/lib/api";
import { realtime } from "#/lib/realtime";

const { ChatMessageKind } = live;

/** The chats of the streams open in the studio (`LiveChats` of `@tokuly/core/live`). */
const liveChats = new LiveChats(chatClient);

/** A stream's chat, oldest first: the latest page, then whatever is pushed. */
export function useChat(streamId: string) {
  return useQuery(liveChats.query(streamId));
}

/** Adds a line the streamer just sent (its push may come before or after the answer). */
export function addOwnMessage(queryClient: QueryClient, message: live.ChatMessage): void {
  liveChats.addOwn(queryClient, message);
}

/**
 * The stream's running totals (gifts above all). Nothing pushes them; a
 * pushed gift has the query read again, which replaces a read on its way.
 */
export function useRealtimeStats(streamId: string, enabled: boolean) {
  return useQuery({
    queryKey: liveKeys.realtimeStats(streamId),
    queryFn: async ({ signal }) =>
      (await analyticsClient().getRealtimeStats({ streamId }, { signal })).stats ?? null,
    enabled,
  });
}

/**
 * Keeps an open stream current while the studio shows it: subscribes to its
 * topic and applies what is pushed (numbers, chat, pins, settings, the end),
 * and reads the stream, its chat, its totals and its polls again whenever the
 * subscription is in effect anew (`docs/realtime-consistency.md`).
 */
export function useStudioRoom(stream: live.Stream): void {
  const queryClient = useQueryClient();
  const streamId = stream.summary?.id ?? "";
  const channelId = stream.summary?.channel?.id ?? "";
  const topic = stream.realtimeTopic;
  // Pushed lines of people the streamer blocked stay out (`LiveChats.apply`).
  useQuery(liveQueries.blocked(friendClient));

  useEffect(() => {
    if (!topic || !streamId) return;
    const offFrame = realtime.onFrame((frame) => {
      if (frame.body.case !== "live" || frame.topic !== topic) return;
      const event = frame.body.value.event;
      liveChats.apply(queryClient, streamId, event);
      if (event.case === "chatMessage" && event.value.kind === ChatMessageKind.GIFT)
        void reread(queryClient, [
          liveKeys.realtimeStats(streamId),
          liveKeys.receivedGifts(channelId, streamId),
        ]);
    });
    const { release } = realtime.subscribe(topic, {
      onSubscribed: () => {
        refreshStream(queryClient, streamId);
        // The polls and gifts too: some may have come or gone while the subscription was away.
        void reread(queryClient, [
          liveKeys.chat(streamId),
          liveKeys.realtimeStats(streamId),
          liveKeys.polls(streamId),
          liveKeys.receivedGifts(channelId, streamId),
        ]);
      },
      onRevoked: () => refreshStream(queryClient, streamId),
    });
    return () => {
      offFrame();
      release();
    };
  }, [queryClient, topic, streamId, channelId]);
}

/**
 * What the live domain tells the streamer alone, about any of their streams:
 * one changed (went on air from OBS, ended, was edited), the encoder came or
 * went. Returns the unsubscribe.
 */
export function followOwnStreams(queryClient: QueryClient): () => void {
  return realtime.onFrame((frame) => {
    if (frame.body.case !== "live" || frame.topic) return;
    const event = frame.body.value.event;
    if (event.case === "streamUpdated") {
      const summary = event.value;
      patchStream(queryClient, summary.id, (stream) => ({ ...stream, summary }));
      refreshStream(queryClient, summary.id);
      // A list being read may have been answered before the change: it is read again, not joined.
      void reread(queryClient, [liveKeys.lists]);
    } else if (event.case === "encoderState") {
      const { streamId, connected, protocol } = event.value;
      patchStream(queryClient, streamId, (stream) => ({
        ...stream,
        studio: stream.studio && {
          ...stream.studio,
          encoderConnected: connected,
          encoderProtocol: protocol,
        },
      }));
      refreshStream(queryClient, streamId);
    }
  });
}
