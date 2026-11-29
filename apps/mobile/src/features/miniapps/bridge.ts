import { type Response, readRequest } from "@tokuly/miniapp/protocol";

/**
 * The host's end of the bridge in the app: which messages of the web view
 * count, what it may load, and the way back to the page.
 *
 * Every frame of the page can reach `window.ReactNativeWebView`, embeds of
 * other sites included. A message counts only when the platform says it came
 * from the main frame (`isTopFrame`, added to react-native-webview by
 * `patches/`) and from the approved origin (Android gives the sender's
 * origin, iOS its frame's security origin). Where the platform cannot tell (an Android
 * web view without the message listener), nothing counts.
 */

/** What `onMessage` hands over (`WebViewMessage`). */
export interface BridgeMessage {
  url: string;
  data: string;
  isTopFrame?: boolean;
  /** iOS: the sender's WKFrameInfo security origin, distinct from its request URL. */
  securityOrigin?: string;
}

function originOf(url: string): string | undefined {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? parsed.origin : undefined;
  } catch {
    return undefined;
  }
}

function canLoadAsFrame(url: string): boolean {
  try {
    const { protocol, pathname } = new URL(url);
    return (
      protocol === "http:" ||
      protocol === "https:" ||
      protocol === "blob:" ||
      protocol === "data:" ||
      (protocol === "about:" && (pathname === "blank" || pathname === "srcdoc"))
    );
  } catch {
    return false;
  }
}

/**
 * The request in a message of the web view, if it is one of the mini app's:
 * `undefined` for anything else (ignore it), `{ error }` for a request that
 * breaks a rule (answer it with the error).
 */
export function readBridgeMessage(
  message: BridgeMessage,
  origin: string,
): ReturnType<typeof readRequest> {
  const senderOrigin = originOf(message.securityOrigin ?? message.url);
  if (message.isTopFrame !== true || senderOrigin !== origin) return undefined;
  let data: unknown;
  try {
    data = JSON.parse(message.data);
  } catch {
    return undefined;
  }
  return readRequest(data);
}

/** What `onShouldStartLoadWithRequest` hands over, as far as `mayLoad` reads it. */
export interface LoadRequest {
  url: string;
  isTopFrame?: boolean;
  /** iOS: false for a new window (`target=_blank`, `window.open`), which loads here. */
  hasTargetFrame?: boolean;
  /** iOS: the main document of the frame being loaded. */
  mainDocumentURL?: string;
}

/**
 * Whether the web view may go to `url`. The page itself stays on the
 * approved origin: no other site, no other app (`intent:`, deep links), no
 * files. Frames inside it load what the mini app embeds (iOS asks about them,
 * Android does not), as frames inside the web's frame do.
 *
 * iOS identifies the destination frame with `WKNavigationAction.targetFrame`.
 * A frame counts as one only inside the mini app's own page
 * (`mainDocumentURL` on its origin) and not as a new window; anything else is
 * the page itself.
 */
export function mayLoad(request: LoadRequest, origin: string): boolean {
  const requestOrigin = originOf(request.url);
  const inner =
    request.isTopFrame === false &&
    request.hasTargetFrame !== false &&
    request.mainDocumentURL !== undefined &&
    originOf(request.mainDocumentURL) === origin &&
    canLoadAsFrame(request.url);
  return inner || (requestOrigin !== undefined && requestOrigin === origin);
}

/**
 * The script that hands `response` to the page: a `message` event no window
 * sent, which is what the SDK listens for. It runs in the main frame, and
 * only while that shows the approved origin.
 */
export function replyScript(response: Response, origin: string): string {
  const payload = JSON.stringify(JSON.stringify(response));
  return `(function () {
  if (window.location.origin !== ${JSON.stringify(origin)}) return;
  window.dispatchEvent(new MessageEvent("message", { data: JSON.parse(${payload}) }));
})();
true;`;
}
