import { useSyncExternalStore } from "react";
import { useMe, useSessionStore } from "#/stores/session";
import { type DeckLayout, EMPTY_LAYOUT, parseLayout } from "./layout";

/**
 * The deck layout of each account, as this browser has it, under
 * `tokuly.deck.<user id>`: the deck is there at once when the app opens,
 * before the account's settings arrive. The account keeps the layout too
 * (`appearance.deck`, the same on every computer): `./background.tsx` takes
 * it over from there and saves the changes made here. Like every account
 * entry the copy goes when the session ends (`#/seams/sign-out`); switching
 * accounts keeps each one's deck. Tabs of the same browser follow each
 * other's changes.
 */
const KEY_PREFIX = "tokuly.deck.";

const layouts = new Map<string, DeckLayout>();
const listeners = new Set<() => void>();
const changeListeners = new Set<(userId: string, layout: DeckLayout) => void>();

const notify = () => {
  for (const listener of listeners) listener();
};

function read(userId: string): DeckLayout {
  try {
    return parseLayout(window.localStorage.getItem(KEY_PREFIX + userId));
  } catch {
    return EMPTY_LAYOUT;
  }
}

function layoutOf(userId: string): DeckLayout {
  let layout = layouts.get(userId);
  if (!layout) {
    layout = read(userId);
    layouts.set(userId, layout);
  }
  return layout;
}

function subscribe(listener: () => void): () => void {
  if (listeners.size === 0) window.addEventListener("storage", onStorage);
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) window.removeEventListener("storage", onStorage);
  };
}

/** Another tab changed a deck: read it again. */
function onStorage(event: StorageEvent): void {
  if (event.key === null) layouts.clear();
  else if (event.key.startsWith(KEY_PREFIX)) layouts.delete(event.key.slice(KEY_PREFIX.length));
  else return;
  notify();
}

function keep(userId: string, layout: DeckLayout): void {
  layouts.set(userId, layout);
  try {
    window.localStorage.setItem(KEY_PREFIX + userId, JSON.stringify(layout));
  } catch {
    // Storage that is full or blocked: the deck lasts until the page is closed.
  }
  notify();
}

/** Applies `change` to the account's layout and keeps the result. */
export function changeDeck(userId: string, change: (layout: DeckLayout) => DeckLayout): void {
  const current = layoutOf(userId);
  const next = change(current);
  if (next === current) return;
  keep(userId, next);
  for (const listener of changeListeners) listener(userId, next);
}

/** Calls `listener` with every change made in this tab (not those taken over with `adoptDeck`). */
export function onDeckChanged(listener: (userId: string, layout: DeckLayout) => void): () => void {
  changeListeners.add(listener);
  return () => changeListeners.delete(listener);
}

/** Takes over the layout the account has (made on another computer). */
export function adoptDeck(userId: string, layout: DeckLayout): void {
  if (JSON.stringify(layout) === JSON.stringify(layoutOf(userId))) return;
  keep(userId, layout);
}

/** The account's layout as this browser holds it: `undefined` if it never had one here. */
export function storedDeck(userId: string): DeckLayout | undefined {
  try {
    if (window.localStorage.getItem(KEY_PREFIX + userId) === null) return undefined;
  } catch {
    return undefined;
  }
  return layoutOf(userId);
}

/** Forgets every layout held in memory (the account signed out; storage goes by itself). */
export function forgetDecks(): void {
  layouts.clear();
  notify();
}

/** The deck needs this much room: on narrower screens (phones) the app stays as it is. */
export const WIDE_ENOUGH = "(min-width: 1024px)";

function subscribeToWidth(notify: () => void): () => void {
  const media = window.matchMedia(WIDE_ENOUGH);
  media.addEventListener("change", notify);
  return () => media.removeEventListener("change", notify);
}

/** Whether the screen is wide enough for the deck right now. */
export function useWideEnough(): boolean {
  return useSyncExternalStore(
    subscribeToWidth,
    () => window.matchMedia(WIDE_ENOUGH).matches,
    () => false,
  );
}

/** Whether the deck is on for the signed-in account and the screen has room for it: outside React. */
export function deckOffered(): boolean {
  const session = useSessionStore.getState().state;
  const userId = session.status === "signedIn" ? session.me.user?.id : undefined;
  return Boolean(userId && layoutOf(userId).enabled && window.matchMedia(WIDE_ENOUGH).matches);
}

/** Whether the deck is on for the signed-in account and the screen has room for it. */
export function useDeckOffered(): boolean {
  const { layout } = useDeck();
  return useWideEnough() && layout.enabled;
}

/** The signed-in account's layout (empty while nobody is), and how to change it. */
export function useDeck(): {
  layout: DeckLayout;
  change(change: (layout: DeckLayout) => DeckLayout): void;
} {
  const userId = useMe()?.user?.id;
  const layout = useSyncExternalStore(
    subscribe,
    () => (userId ? layoutOf(userId) : EMPTY_LAYOUT),
    () => EMPTY_LAYOUT,
  );
  return {
    layout,
    change: (change) => {
      if (userId) changeDeck(userId, change);
    },
  };
}
