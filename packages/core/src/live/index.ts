/**
 * Live logic every app shares: query keys and options, the rules of gifts
 * (tiers, typed amounts, one key per attempt), of the chat (merging pushes,
 * highlights, slow mode, who may write, who may moderate a line, mentions),
 * of polls, countdowns and masked stream keys, the kinds and defaults of
 * OBS widgets, and the cache: a stream under both its IDs, its chat with pushes kept
 * across a read, and what every pushed `LiveEvent` changes.
 * Players, the realtime subscription and the studio stay in each app.
 */
export {
  LiveChats,
  liveQueries,
  patchStream,
  raidTargetGone,
  refreshStream,
  storePoll,
  storeStream,
} from "./cache";
export { liveKeys } from "./keys";
export {
  activeHighlights,
  addChatMessages,
  authorName,
  CHAT_LIMIT,
  CHAT_MAX_LENGTH,
  CHAT_ROLE_KEYS,
  type ChatLineRights,
  chatBlockReason,
  chatLineRights,
  chatTextParts,
  countdownParts,
  exactCoins,
  type GiftAttempt,
  giftAttempt,
  giftEntry,
  maskSecret,
  maskUrl,
  mentionOf,
  mergePoll,
  newIdempotencyKey,
  type PendingGift,
  PendingGiftSchema,
  POLL_RESULT_SECONDS,
  parseCoins,
  pollShares,
  pollVisible,
  removeChatMessage,
  removeChatUser,
  sameGift,
  slowModeWait,
  tierByLevel,
  tierFor,
} from "./model";
export {
  boundedNumber,
  OVERLAY_KINDS,
  OVERLAY_LIMIT,
  type OverlayKindKey,
  overlayKindKey,
  overlaySettings,
} from "./overlays";
export {
  checkPoll,
  cleanPollText,
  POLL_RULES,
  type PollCheck,
  type PollProblem,
  pollTextLength,
} from "./poll-rules";
