import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
// The settings query and its saving queue, without the rest of the settings feature.
import { changeSettings, useSettings } from "#/features/settings/data";
import { useMe } from "#/stores/session";
import { adoptDeck, deckUnsaved, markUnsaved, onDeckChanged, storedDeck } from "./deck-store";
import { type DeckLayout, layoutForAccount, layoutFromAccount } from "./layout";

/** How long after the last change the layout is saved: a drag or a few key presses are one save. */
const SAVE_AFTER_MS = 800;

/**
 * Keeps the deck the same on every computer: the layout the account has
 * (`appearance.deck`) is taken over when it arrives or changes, and changes
 * made here are saved to the account.
 *
 * A change made here is marked unsaved in this browser at once
 * (`deckUnsaved`), and the mark goes once the account has it. A page
 * reloaded or closed within a save's wait (or with the save still on its way)
 * would otherwise open on the account's older layout: when the account's
 * copy first arrives on a page and the mark is there, the layout here is
 * saved instead of replaced. Later, the account's copy is taken over as
 * before: a save the server refused is rolled back to what it kept, and is
 * not tried again and again. A deck set up before the account kept one is
 * saved the first time.
 */
export default function DeckSync() {
  const queryClient = useQueryClient();
  const userId = useMe()?.user?.id;
  const appearance = useSettings().data?.appearance;
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  /** Counts the changes made here: a save clears the mark only if none came after it. */
  const changes = useRef(0);
  /**
   * Saves of this tab not answered yet. Meanwhile the account's copy (a refetch, an earlier
   * save's answer) is older than this tab: taking it over would undo the change on its way.
   */
  const sending = useRef(0);
  /** The account whose copy has arrived on this page already. */
  const arrived = useRef<string | undefined>(undefined);

  useEffect(() => {
    if (!userId) return;
    let latest: DeckLayout | undefined;
    const flush = () => {
      if (!timer.current || !latest) return;
      clearTimeout(timer.current);
      timer.current = undefined;
      save(queryClient, userId, latest, changes, sending);
    };
    const off = onDeckChanged((owner, layout) => {
      if (owner !== userId) return;
      changes.current += 1;
      latest = layout;
      clearTimeout(timer.current);
      timer.current = setTimeout(flush, SAVE_AFTER_MS);
    });
    // Leaving the page: what waits is sent now (it stays marked unsaved until it is in).
    window.addEventListener("pagehide", flush);
    return () => {
      off();
      window.removeEventListener("pagehide", flush);
      // Not sent on a switch of accounts (it would go to the next one's settings): still
      // marked, it is saved when this account is back.
      clearTimeout(timer.current);
      timer.current = undefined;
    };
  }, [userId, queryClient]);

  const saved = appearance?.deck;
  // Compared by value: a save's answer repeats what this tab already shows.
  const account = appearance ? JSON.stringify(saved ? layoutFromAccount(saved) : null) : undefined;
  useEffect(() => {
    if (!userId || account === undefined || timer.current || sending.current > 0) return;
    const here = storedDeck(userId);
    const first = arrived.current !== userId;
    arrived.current = userId;
    if (first && here && deckUnsaved(userId)) {
      // The account has it already (the page went before the answer), or is behind this one.
      if (account === JSON.stringify(here)) markUnsaved(userId, false);
      else save(queryClient, userId, here, changes, sending);
      return;
    }
    const layout = JSON.parse(account);
    if (layout) {
      if (adoptDeck(userId, layout)) markUnsaved(userId, false);
      return;
    }
    if (here && (here.enabled || here.columns.length > 0))
      save(queryClient, userId, here, changes, sending);
  }, [userId, account, queryClient]);

  return null;
}

/** Saves `layout` to the account; once it is in, and nothing changed meanwhile, it is no longer unsaved. */
function save(
  queryClient: QueryClient,
  userId: string,
  layout: DeckLayout,
  changes: { current: number },
  sending: { current: number },
): void {
  const at = changes.current;
  sending.current += 1;
  void changeSettings(queryClient, "appearance", { deck: layoutForAccount(layout) }).then(
    (taken) => {
      sending.current -= 1;
      if (taken && changes.current === at) markUnsaved(userId, false);
    },
  );
}
