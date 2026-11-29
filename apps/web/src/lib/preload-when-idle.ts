import { type AnyRouter, useRouter } from "@tanstack/react-router";
import { useEffect } from "react";

/** The Network Information API, where the browser has it (Chromium; `type` on Android only). */
interface Connection {
  saveData?: boolean;
  effectiveType?: string;
  type?: string;
}

const connection = () => (navigator as { connection?: Connection }).connection;

/**
 * Whether data is likely free here: Wi-Fi or a cable, as the browser says;
 * when it does not say (desktop Chrome, Firefox, Safari), a computer (a fine
 * pointer that can hover) rather than a phone, which may be on mobile data.
 */
function unmetered(): boolean {
  const type = connection()?.type;
  if (type) return type === "wifi" || type === "ethernet";
  return window.matchMedia("(hover: hover) and (pointer: fine)").matches;
}

/** Runs `task` once the browser has nothing else to do (Safari has no idle callback: a moment later). */
function whenIdle(task: () => void): () => void {
  if (typeof window.requestIdleCallback === "function") {
    const handle = window.requestIdleCallback(task, { timeout: 10_000 });
    return () => window.cancelIdleCallback(handle);
  }
  const handle = setTimeout(task, 1_500);
  return () => clearTimeout(handle);
}

const done = new Set<string>();

/** The code of every route `path` goes through (layouts and the page), not its data. */
function loadCode(router: AnyRouter, path: string): Promise<unknown> {
  const [routes] = router.getMatchedRoutes(path);
  return Promise.all(routes.map((route) => router.loadRouteChunk(route)));
}

/**
 * Loads the code of the pages at `paths` while the browser is idle, one page
 * at a time, once per visit: a tap without a pointer resting on the link
 * first (a phone) has no "intent" to preload on, and would wait for it.
 * Only the code: the pages fetch their data when opened. Not on a connection
 * that saves data or is slow. The pages in `heavy` (code a phone should not
 * fetch on mobile data for a page that may never be opened) only where data
 * is likely free (`unmetered`).
 */
export function usePreloadWhenIdle(paths: readonly string[], heavy: readonly string[] = []): void {
  const router = useRouter();
  const key = paths.join(" ");
  const heavyKey = heavy.join(" ");
  useEffect(() => {
    const info = connection();
    if (info?.saveData || /2g/.test(info?.effectiveType ?? "")) return;
    const wanted = key
      .split(" ")
      .filter((path) => !heavyKey.split(" ").includes(path) || unmetered());
    const waiting = wanted.filter((path) => path && !done.has(path));
    let cancel = () => {};
    const next = () => {
      const path = waiting.shift();
      if (!path) return;
      cancel = whenIdle(() => {
        void loadCode(router, path).then(
          () => {
            done.add(path);
            next();
          },
          // Offline or a failed chunk: the page loads its code when opened, as before.
          () => {},
        );
      });
    };
    next();
    return () => cancel();
  }, [router, key, heavyKey]);
}
