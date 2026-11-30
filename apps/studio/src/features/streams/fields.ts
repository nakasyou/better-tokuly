import { common } from "@tokuly/api";

const { Visibility } = common;

/** The audiences the studio offers; the rest (circles, close friends) stay on the web's form. */
export const AUDIENCES = [
  { value: Visibility.PUBLIC, key: "public" },
  { value: Visibility.UNLISTED, key: "unlisted" },
  { value: Visibility.FRIENDS, key: "friends" },
  { value: Visibility.PRIVATE, key: "private" },
] as const;

/** Whether the studio offers `visibility` (the others are set on the web). */
export function offeredAudience(visibility: common.Visibility): boolean {
  return AUDIENCES.some((audience) => audience.value === visibility);
}

/** `datetime-local`'s value for a moment, on this computer's clock. */
export function localInput(ms: number): string {
  const at = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return at.toISOString().slice(0, 16);
}

/** The control style of the stream dialogs. */
export const CONTROL =
  "h-11 rounded-control border-2 border-line bg-surface px-3 font-medium focus:border-brand";
