import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
// The settings query and its saving queue, without the rest of the settings feature.
import { changeSettings, useSettings } from "#/features/settings/data";
import { useMe } from "#/stores/session";
import { adoptDeck, onDeckChanged, storedDeck } from "./deck-store";
import { layoutForAccount, layoutFromAccount } from "./layout";

/** How long after the last change the layout is saved: a drag or a few key presses are one save. */
const SAVE_AFTER_MS = 800;

/**
 * Keeps the deck the same on every computer: the layout the account has
 * (`appearance.deck`) is taken over when it arrives or changes, unless a
 * change made here is still waiting to be saved; changes made here are saved
 * to the account. A deck set up before the account kept one is saved the
 * first time.
 */
export default function DeckSync() {
  const queryClient = useQueryClient();
  const userId = useMe()?.user?.id;
  const appearance = useSettings().data?.appearance;
  const unsaved = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    if (!userId) return;
    const off = onDeckChanged((owner, layout) => {
      if (owner !== userId) return;
      clearTimeout(unsaved.current);
      unsaved.current = setTimeout(() => {
        unsaved.current = undefined;
        changeSettings(queryClient, "appearance", { deck: layoutForAccount(layout) });
      }, SAVE_AFTER_MS);
    });
    return () => {
      off();
      clearTimeout(unsaved.current);
      unsaved.current = undefined;
    };
  }, [userId, queryClient]);

  const saved = appearance?.deck;
  // Compared by value: a save's answer repeats what this tab already shows.
  const account = appearance ? JSON.stringify(saved ? layoutFromAccount(saved) : null) : undefined;
  useEffect(() => {
    if (!userId || account === undefined || unsaved.current) return;
    const layout = JSON.parse(account);
    if (layout) {
      adoptDeck(userId, layout);
      return;
    }
    const here = storedDeck(userId);
    if (here && (here.enabled || here.columns.length > 0))
      changeSettings(queryClient, "appearance", { deck: layoutForAccount(here) });
  }, [userId, account, queryClient]);

  return null;
}
