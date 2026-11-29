/**
 * The Tokuly server this install talks to: one origin that serves the API
 * under `/api`, the realtime endpoints and the web app. The person chooses it
 * on first launch (`features/server`), and the choice is kept in the webview's
 * storage; changing it starts the app over, so everything below is read once.
 *
 * `VITE_TOKULY_URL` (read at build time) is only the address offered there. A
 * development build (`pnpm dev`, `tauri dev`) talks to it, or to the web dev
 * server, without asking.
 */
import { keptServer } from "@tokuly/core/server";

const SERVER_KEY = "tokuly.studio.server";

/** The address the server screen offers before anything is typed. */
export const OFFERED_SERVER = (
  import.meta.env.VITE_TOKULY_URL ?? (import.meta.env.DEV ? "http://localhost:3000" : "")
).replace(/\/+$/, "");

/** Plain http is taken for this machine and private networks in development only. */
export const ALLOW_LOCAL_HTTP = import.meta.env.DEV;

function chosenServer(): string | null {
  try {
    return keptServer(window.localStorage.getItem(SERVER_KEY), {
      allowLocalHttp: ALLOW_LOCAL_HTTP,
    });
  } catch {
    return null;
  }
}

/** The server of this run; empty until one is chosen (the app shows the server screen then). */
export const SERVER_URL = chosenServer() ?? (import.meta.env.DEV ? OFFERED_SERVER : "");

/**
 * Keeps `origin` as the server and starts the app over on it. Each server's
 * sign-in is its own keychain entry: coming back to a server finds its account.
 */
export function switchServer(origin: string): boolean {
  try {
    window.localStorage.setItem(SERVER_KEY, origin);
  } catch {
    return false;
  }
  window.location.reload();
  return true;
}

export const API_URL = `${SERVER_URL}/api`;

/**
 * Whether `url` is a page of the chosen server. What the server hands out (an overlay's URL) is
 * always on its own origin; anything else is not shown inside the app.
 */
export function onServer(url: string): boolean {
  try {
    return new URL(url).origin === new URL(SERVER_URL).origin;
  } catch {
    return false;
  }
}

/** The web app: where the studio sends people for what it does not do (making a channel). */
export const WEB_URL = SERVER_URL;

/** Shown to the server with every session this app opens. */
export const APP_VERSION = "0.1.0";
