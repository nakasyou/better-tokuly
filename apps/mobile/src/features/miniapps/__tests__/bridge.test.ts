import { answer, PROTOCOL } from "@tokuly/miniapp/protocol";
import { mayLoad, readBridgeMessage, replyScript } from "../bridge";

const ORIGIN = "https://warikan.example";
const hello = JSON.stringify({ protocol: PROTOCOL, id: "1", call: { method: "hello" } });

describe("readBridgeMessage", () => {
  it("reads requests from the main frame of the approved origin", () => {
    // Android names the sender's origin; iOS supplies both the final frame URL and security origin.
    for (const url of [ORIGIN, `${ORIGIN}/?total=3600`])
      expect(readBridgeMessage({ url, data: hello, isTopFrame: true }, ORIGIN)).toEqual({
        id: "1",
        call: { method: "hello" },
      });
    expect(
      readBridgeMessage(
        {
          url: `${ORIGIN}/after-redirect`,
          securityOrigin: `${ORIGIN}/`,
          data: hello,
          isTopFrame: true,
        },
        ORIGIN,
      ),
    ).toEqual({ id: "1", call: { method: "hello" } });
  });

  it("ignores frames inside it, other origins, and senders the platform cannot name", () => {
    for (const message of [
      { url: ORIGIN, data: hello, isTopFrame: false },
      { url: ORIGIN, data: hello },
      { url: "https://ads.example", data: hello, isTopFrame: true },
      {
        url: `${ORIGIN}/`,
        securityOrigin: "https://ads.example/",
        data: hello,
        isTopFrame: true,
      },
      { url: `${ORIGIN}/`, securityOrigin: "", data: hello, isTopFrame: true },
      { url: "http://warikan.example", data: hello, isTopFrame: true },
      // A sandboxed frame: an opaque origin.
      { url: "null", data: hello, isTopFrame: true },
      { url: ORIGIN, data: "not json", isTopFrame: true },
      {
        url: ORIGIN,
        data: JSON.stringify({ id: "1", call: { method: "hello" } }),
        isTopFrame: true,
      },
    ])
      expect(readBridgeMessage(message, ORIGIN)).toBeUndefined();
  });

  it("hands over the rule a request breaks", () => {
    const data = JSON.stringify({ protocol: PROTOCOL, id: "2", call: { method: "getLocation" } });
    expect(readBridgeMessage({ url: ORIGIN, data, isTopFrame: true }, ORIGIN)).toMatchObject({
      id: "2",
      error: { code: "UNKNOWN_METHOD" },
    });
  });
});

describe("mayLoad", () => {
  it("keeps the page on the approved origin; frames inside it load what it embeds", () => {
    expect(mayLoad({ url: `${ORIGIN}/split?n=3`, isTopFrame: true }, ORIGIN)).toBe(true);
    // Android asks about the main frame only, and does not say so.
    expect(mayLoad({ url: `${ORIGIN}/` }, ORIGIN)).toBe(true);
    expect(
      mayLoad(
        { url: "https://maps.example/embed", isTopFrame: false, mainDocumentURL: `${ORIGIN}/` },
        ORIGIN,
      ),
    ).toBe(true);
    for (const url of [
      "https://evil.example/",
      "intent://scan/#Intent;scheme=zxing;end",
      "tokuly://chat/c1",
      "file:///data/data/app.tokuly.mobile/files/session",
      "javascript:alert(1)",
      `${ORIGIN}.evil.example/`,
    ])
      expect(mayLoad({ url, isTopFrame: true }, ORIGIN)).toBe(false);
  });
});

describe("mayLoad on iOS", () => {
  // `isTopFrame` there comes from WKNavigationAction.targetFrame.isMainFrame.
  it("counts a frame only inside the mini app's own page, and never a new window", () => {
    const evil = "https://evil.example/";
    // No main document named, a page elsewhere around it, or a new window: the page itself.
    for (const request of [
      { url: evil, isTopFrame: false },
      { url: evil, isTopFrame: false, mainDocumentURL: "https://other.example/" },
      { url: evil, isTopFrame: false, hasTargetFrame: false, mainDocumentURL: `${ORIGIN}/` },
      { url: evil, isTopFrame: true, hasTargetFrame: true, mainDocumentURL: `${ORIGIN}/` },
    ])
      expect(mayLoad(request, ORIGIN)).toBe(false);
    expect(
      mayLoad({ url: `${ORIGIN}/next`, isTopFrame: false, hasTargetFrame: false }, ORIGIN),
    ).toBe(true);
  });

  it("allows web embeds but never hands custom URL schemes to another app", () => {
    for (const url of [
      "tel:+15551234567",
      "sms:+15551234567",
      "tokuly://chat/c1",
      "file:///tmp/a",
    ]) {
      expect(
        mayLoad(
          { url, isTopFrame: false, hasTargetFrame: true, mainDocumentURL: `${ORIGIN}/` },
          ORIGIN,
        ),
      ).toBe(false);
    }
    expect(
      mayLoad(
        {
          url: "https://maps.example/embed",
          isTopFrame: false,
          hasTargetFrame: true,
          mainDocumentURL: `${ORIGIN}/`,
        },
        ORIGIN,
      ),
    ).toBe(true);
  });

  it("allows local frame documents only inside the approved mini app", () => {
    for (const url of [
      "about:blank",
      "about:srcdoc",
      "data:text/html,embedded",
      "blob:https://warikan.example/id",
    ]) {
      expect(
        mayLoad(
          { url, isTopFrame: false, hasTargetFrame: true, mainDocumentURL: `${ORIGIN}/` },
          ORIGIN,
        ),
      ).toBe(true);
      expect(mayLoad({ url, isTopFrame: true }, ORIGIN)).toBe(false);
    }
    for (const request of [
      { url: "about:srcdoc", isTopFrame: true },
      {
        url: "about:srcdoc",
        isTopFrame: false,
        hasTargetFrame: false,
        mainDocumentURL: `${ORIGIN}/`,
      },
      { url: "about:srcdoc", isTopFrame: false, hasTargetFrame: true },
      {
        url: "about:srcdoc",
        isTopFrame: false,
        hasTargetFrame: true,
        mainDocumentURL: "https://other.example/",
      },
      {
        url: "about:config",
        isTopFrame: false,
        hasTargetFrame: true,
        mainDocumentURL: `${ORIGIN}/`,
      },
    ]) {
      expect(mayLoad(request, ORIGIN)).toBe(false);
    }
    for (const url of ["javascript:alert(1)", "file:///tmp/a"]) {
      expect(
        mayLoad(
          { url, isTopFrame: false, hasTargetFrame: true, mainDocumentURL: `${ORIGIN}/` },
          ORIGIN,
        ),
      ).toBe(false);
    }
  });
});

describe("replyScript", () => {
  /** Runs the script in a page at `origin`; what the page heard. */
  function runIn(origin: string, script: string): unknown[] {
    const heard: unknown[] = [];
    const window = {
      location: { origin },
      dispatchEvent: (event: { data: unknown }) => heard.push(event.data),
    };
    class MessageEvent {
      data: unknown;
      constructor(_type: string, init: { data: unknown }) {
        this.data = init.data;
      }
    }
    new Function("window", "MessageEvent", script)(window, MessageEvent);
    return heard;
  }

  it("hands the answer, as sent, to the page on the approved origin", () => {
    const response = answer("1", { title: "</script> \"'`$ {x}", n: 3 });
    expect(runIn(ORIGIN, replyScript(response, ORIGIN))).toEqual([response]);
  });

  it("says nothing to a page that is somewhere else", () => {
    expect(runIn("https://evil.example", replyScript(answer("1", {}), ORIGIN))).toEqual([]);
  });
});
