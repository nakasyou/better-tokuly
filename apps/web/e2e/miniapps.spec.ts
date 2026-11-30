import type { APIRequestContext, Page } from "@playwright/test";
import { PROTOCOL } from "@tokuly/miniapp/protocol";
import { type SampleServer, serveSample } from "../../miniapp-sample/serve";
import {
  type Account,
  adminAccount,
  befriend,
  createAccount,
  expect,
  RpcError,
  rpc,
  takePolicyViolations,
  test,
} from "./support";

const MINI_APPS = "tokuly.dev.v1.MiniAppService";
const MESSAGES = "tokuly.chat.v1.MessageService";

/**
 * A page that does what a hostile mini app would: asks for what its manifest
 * does not, sends broken requests and reaches for the page around it. It
 * writes each answer into `#log`; its button tries to leave for another origin.
 */
const HOSTILE = `<!doctype html><meta charset="utf-8"><title>hostile</title>
<pre id="log"></pre><button id="leave">leave</button>
<script>
const log = (line) => { document.getElementById("log").textContent += line + "\\n"; };
const ask = (call, id) => new Promise((resolve) => {
  const listener = (event) => {
    if (event.data && event.data.id === id) { removeEventListener("message", listener); resolve(event.data); }
  };
  addEventListener("message", listener);
  parent.postMessage({ protocol: "${PROTOCOL}", id, call }, "*");
});
(async () => {
  for (const [name, call] of [
    ["profile", { method: "getProfile" }],
    ["friends", { method: "pickFriends", max: 5 }],
    ["share", { method: "shareCard", card: { title: "hi", path: "/" } }],
    ["broken", { method: "shareCard", card: { title: "hi", path: "https://evil.example/" } }],
    ["unknown", { method: "getLocation" }],
  ]) {
    const answer = await ask(call, name);
    log(name + " " + (answer.ok ? "ok" : answer.error.code));
  }
  try { void parent.document.title; log("parent open"); } catch { log("parent closed"); }
  try { top.location.href = "https://example.com/"; log("top moved"); } catch { log("top stays"); }
  try { localStorage.setItem("x", "1"); log("storage open"); } catch { log("storage closed"); }
  log("done");
})();
document.getElementById("leave").onclick = () => { location.href = "http://127.0.0.2:9/"; };
</script>`;

/** An approved mini app of a fresh developer, at `path` of the sample server. */
async function approvedMiniApp(
  request: APIRequestContext,
  sample: SampleServer,
  { path, scopes, name = "割り勘" }: { path: string; scopes: string[]; name?: string },
): Promise<string> {
  const developer = await createAccount(request, "dev");
  const { app } = await rpc<{ app: { id: string } }>(
    request,
    "tokuly.dev.v1.AppService/CreateApp",
    {
      name: "割り勘",
      redirectUris: ["https://example.com/callback"],
      scopes: ["notes:read"],
      clientType: "APP_CLIENT_TYPE_PUBLIC",
    },
    developer,
  );
  let revision: number;
  try {
    const { review } = await rpc<{ review: { revision: number } }>(
      request,
      `${MINI_APPS}/SetMiniAppManifest`,
      { appId: app.id, name, launchUrl: `${sample.origin}${path}`, scopes },
      developer,
    );
    revision = review.revision;
  } catch (error) {
    if (!(error instanceof RpcError) || error.reason !== "LAUNCH_URL_INVALID") throw error;
    test.skip(
      true,
      "the API refuses loopback mini apps; run it with TOKULY_DEV_MINI_APP_ALLOW_LOOPBACK=true",
    );
    return "";
  }
  await rpc(request, `${MINI_APPS}/SubmitMiniApp`, { appId: app.id }, developer);
  const admin = await adminAccount(request);
  await rpc(
    request,
    "tokuly.dev.v1.MiniAppReviewService/ReviewMiniApp",
    { appId: app.id, revision, approve: true },
    admin,
  );
  return app.id;
}

async function directWith(request: APIRequestContext, as: Account, other: Account) {
  const { conversation } = await rpc<{ conversation: { id: string } }>(
    request,
    "tokuly.chat.v1.ConversationService/OpenDirect",
    { userId: other.userId },
    as,
  );
  return conversation.id;
}

/** A birthdate that makes someone 15 today. */
function fifteenYearsAgo(): string {
  const date = new Date();
  date.setFullYear(date.getFullYear() - 15);
  return date.toISOString().slice(0, 10);
}

const frameOf = (page: Page) => page.frameLocator('[data-testid="mini-app-frame"]');

test.describe("mini apps", () => {
  let sample: SampleServer;
  test.beforeEach(async ({ baseURL }) => {
    sample = await serveSample({
      hostOrigins: [new URL(baseURL ?? "").origin],
      pages: { "/hostile.html": HOSTILE },
    });
  });
  test.afterEach(async () => {
    await sample.close();
  });

  test("opens from a chat card, asks once, and shares a card back", async ({
    page,
    request,
    me,
    baseURL,
  }, testInfo) => {
    const appId = await approvedMiniApp(request, sample, {
      path: "/",
      scopes: ["profile", "friends"],
    });
    const yui = await createAccount(request, "yui");
    await befriend(request, me, yui);
    // A friend who is 15: listed in the picker, but never handed to a mini app.
    const kid = await createAccount(request, "kid", { birthdate: fifteenYearsAgo() });
    await befriend(request, kid, me);
    const conversationId = await directWith(request, me, yui);
    await rpc(
      request,
      `${MESSAGES}/SendMessage`,
      {
        conversationId,
        clientId: crypto.randomUUID(),
        text: `みんなで割り勘しよ!\n${new URL(baseURL ?? "").origin}/miniapps/${appId}`,
      },
      yui,
    );

    await page.goto(`/chat/${conversationId}`);
    const card = page.getByTestId("mini-app-card");
    await expect(card).toContainText("割り勘");
    await card.click();
    await expect(page).toHaveURL(/\/miniapps\/[^?]+\?c=.+&o=http/);

    // The sample asks who the person is as it starts: once, and only for what it declared.
    const consent = page.getByRole("dialog");
    await expect(consent).toContainText("「割り勘」に許可する?");
    await expect(consent.getByTestId("mini-app-scopes")).toContainText("表示名とアイコン");
    await page.screenshot({ path: testInfo.outputPath("consent.png") });
    await consent.getByRole("button", { name: "許可する" }).click();
    const frame = frameOf(page);
    await expect(frame.locator("#hello")).toHaveText(`こんにちは、${me.displayName}さん!`);
    // Where a card would go is held back for now (see the share sheet below).
    let nameConversation: () => void = () => undefined;
    const conversationNamed = new Promise<void>((resolve) => {
      nameConversation = resolve;
    });
    await page.route("**/tokuly.chat.v1.ConversationService/GetConversation", async (route) => {
      await conversationNamed;
      await route.continue();
    });
    await page.reload();
    await expect(frameOf(page).locator("#hello")).toHaveText(`こんにちは、${me.displayName}さん!`);
    await expect(page.getByRole("dialog")).toHaveCount(0);

    // Friends: only the ones the person picks.
    await frameOf(page).getByRole("button", { name: "友達をえらぶ" }).click();
    const picker = page.getByRole("dialog");
    await expect(picker).toContainText("友達をえらぼう");
    const kidRow = picker.getByRole("button", { name: /kid/ });
    await expect(kidRow).toContainText("この友達はミニアプリにわたせないよ");
    await expect(kidRow).toBeDisabled();
    await picker.getByRole("button", { name: /yui/ }).click();
    await page.screenshot({ path: testInfo.outputPath("picker.png") });
    await picker.getByRole("button", { name: "1人をわたす" }).click();
    await expect(frameOf(page).locator("#each")).toHaveText("¥6,000");
    // The mini app got its own IDs for the two, never Tokuly's IDs or handles.
    const received = await frameOf(page)
      .locator("[data-person]")
      .evaluateAll((elements) =>
        elements.map((element) => (element as HTMLElement).dataset.person ?? ""),
      );
    expect(received).toHaveLength(3);
    expect(new Set(received).size).toBe(2);
    for (const id of received) {
      expect(id).toMatch(/^[A-Za-z0-9_-]{22}$/);
      for (const known of [me.userId, yui.userId, me.handle, yui.handle])
        expect(id).not.toContain(known);
    }
    const frameHtml = await frameOf(page).locator("body").innerHTML();
    for (const known of [me.userId, yui.userId, me.handle, yui.handle])
      expect(frameHtml).not.toContain(known);
    await page.screenshot({ path: testInfo.outputPath("mini-app.png") });

    // A card goes to the chat only once the person sends it.
    await frameOf(page).getByRole("button", { name: "チャットに送る" }).click();
    const share = page.getByRole("dialog");
    await expect(share.getByTestId("mini-app-share-preview")).toContainText(
      "割り勘: ¥12,000 を2人で",
    );
    // It says where the card goes, and cannot be sent before the person can read that.
    await expect(share).toContainText("「割り勘」がこのカードを「…」に送ろうとしています。");
    // Longer than the button takes to arm (`ARM_DELAY_MS`): still not while the name is missing.
    await page.waitForTimeout(1_500);
    await expect(share.getByRole("button", { name: "送る" })).toBeDisabled();
    nameConversation();
    await expect(share).toContainText("「割り勘」がこのカードを「yui」に送ろうとしています。");
    await page.screenshot({ path: testInfo.outputPath("share.png") });
    await share.getByRole("button", { name: "送る" }).click();
    await expect(frameOf(page).locator("#status")).toHaveText("チャットに送ったよ!");
    // A page the frame navigates to still finds Tokuly (no referrer there).
    await frameOf(page).getByRole("link", { name: "最初からやりなおす" }).click();
    await expect(frameOf(page).locator("#total")).toHaveValue("12000");
    await expect(frameOf(page).locator("#hello")).toHaveText(`こんにちは、${me.displayName}さん!`);
    await expect
      .poll(async () => {
        const { messages = [] } = await rpc<{ messages?: { text: string }[] }>(
          request,
          `${MESSAGES}/ListMessages`,
          { conversationId, limit: 20 },
          yui,
        );
        return messages.map((message) => message.text).find((text) => text.startsWith("割り勘:"));
      })
      .toMatch(new RegExp(`/miniapps/${appId}\\?p=%2F%3Ftotal%3D12000%26n%3D2$`));

    // Back in the chat, the shared card opens the same split.
    await page.getByRole("link", { name: "もどる" }).click();
    await expect(page.getByTestId("mini-app-card")).toHaveCount(2);
    await page.screenshot({ path: testInfo.outputPath("chat.png") });
    await page.getByTestId("mini-app-card").last().click();
    await expect(frameOf(page).locator("#total")).toHaveValue("12000");
  });

  test("a sheet stays while its yes is on its way; a card sent again after a lost answer posts once", async ({
    page,
    request,
    me,
  }) => {
    const appId = await approvedMiniApp(request, sample, {
      path: "/",
      scopes: ["profile", "friends"],
    });
    const yui = await createAccount(request, "yui");
    await befriend(request, me, yui);
    const conversationId = await directWith(request, me, yui);
    // The grant is held back until the test lets it go.
    let grantGoes: () => void = () => undefined;
    const grantHeld = new Promise<void>((resolve) => {
      grantGoes = resolve;
    });
    await page.route("**/tokuly.dev.v1.MiniAppService/GrantMiniApp", async (route) => {
      await grantHeld;
      await route.continue();
    });
    await page.goto(
      `/miniapps/${appId}?c=${conversationId}&o=${encodeURIComponent(sample.origin)}`,
    );

    // "Allow" pressed: neither Escape nor "not now" closes the sheet under it.
    const consent = page.getByRole("dialog");
    await consent.getByRole("button", { name: "許可する" }).click();
    await page.keyboard.press("Escape");
    await expect(consent.getByRole("button", { name: "今はしない" })).toBeDisabled();
    await expect(consent).toBeVisible();
    await expect(frameOf(page).locator("#status")).toHaveText("");
    grantGoes();
    await expect(frameOf(page).locator("#hello")).toHaveText(`こんにちは、${me.displayName}さん!`);
    await expect(page.getByRole("dialog")).toHaveCount(0);

    // The first send reaches the server, but its answer is lost; the second is the same message.
    let sends = 0;
    await page.route("**/tokuly.chat.v1.MessageService/SendMessage", async (route) => {
      sends += 1;
      if (sends > 1) return route.continue();
      await route.fetch();
      await route.abort("failed");
    });
    await frameOf(page).getByRole("button", { name: "チャットに送る" }).click();
    const share = page.getByRole("dialog");
    const send = share.getByRole("button", { name: "送る" });
    await send.click();
    await expect.poll(() => sends).toBe(1);
    await expect(share).toBeVisible();
    await send.click();
    await expect(frameOf(page).locator("#status")).toHaveText("チャットに送ったよ!");
    const { messages = [] } = await rpc<{ messages?: { text: string }[] }>(
      request,
      `${MESSAGES}/ListMessages`,
      { conversationId, limit: 20 },
      yui,
    );
    expect(messages.filter((message) => message.text.startsWith("割り勘:"))).toHaveLength(1);
  });

  test("the bridge answers its own frame only, and only within the manifest", async ({
    page,
    request,
    me: _me,
  }) => {
    const appId = await approvedMiniApp(request, sample, { path: "/hostile.html", scopes: [] });
    await page.goto(`/miniapps/${appId}?o=${encodeURIComponent(sample.origin)}`);
    const log = frameOf(page).locator("#log");
    await expect(log).toContainText("done");
    expect((await log.textContent())?.trim().split("\n")).toEqual([
      "profile SCOPE_NOT_REQUESTED",
      "friends SCOPE_NOT_REQUESTED",
      "share NOT_IN_CONVERSATION",
      "broken INVALID_REQUEST",
      "unknown UNKNOWN_METHOD",
      "parent closed",
      "top stays",
      "storage closed",
      "done",
    ]);
    await expect(page.getByRole("dialog")).toHaveCount(0);

    // Requests from anything but the mini app's frame are not answered: this
    // window itself, and a frame of this origin put on the page.
    const answered = await page.evaluate(async (protocol) => {
      const request = { protocol, id: "forged", call: { method: "hello" } };
      const helper = document.createElement("iframe");
      document.body.append(helper);
      let answers = 0;
      const count = (event: MessageEvent) => {
        if (event.data?.id === "forged" && "ok" in event.data) answers += 1;
      };
      window.addEventListener("message", count);
      helper.contentWindow?.addEventListener("message", count);
      window.postMessage(request, "*");
      helper.contentWindow?.parent.postMessage(request, "*");
      await new Promise((resolve) => setTimeout(resolve, 500));
      return answers;
    }, PROTOCOL);
    expect(answered).toBe(0);

    // The frame cannot leave for an origin the page does not allow.
    await frameOf(page).getByRole("button", { name: "leave" }).click();
    await expect
      .poll(() => takePolicyViolations(/frame-src|127\.0\.0\.2/).length)
      .toBeGreaterThan(0);
  });

  test("a mini app that is not approved does not open", async ({ page, request, me: _me }) => {
    const developer = await createAccount(request, "dev");
    const { app } = await rpc<{ app: { id: string } }>(
      request,
      "tokuly.dev.v1.AppService/CreateApp",
      {
        name: "まだ",
        redirectUris: ["https://example.com/callback"],
        scopes: ["notes:read"],
        clientType: "APP_CLIENT_TYPE_PUBLIC",
      },
      developer,
    );
    await page.goto(`/miniapps/${app.id}?o=${encodeURIComponent(sample.origin)}`);
    await expect(page.getByRole("heading", { name: "このミニアプリは開けません" })).toBeVisible();
    await expect(page.getByTestId("mini-app-frame")).toHaveCount(0);
  });

  test("the chat's + finds an approved mini app in the store and sends its card", async ({
    page,
    request,
    me,
  }) => {
    // A name of this test's own: the store lists every approved mini app.
    const name = `日程調整 ${crypto.randomUUID().slice(0, 6)}`;
    const appId = await approvedMiniApp(request, sample, { path: "/", scopes: [], name });
    const yui = await createAccount(request, "yui");
    await befriend(request, me, yui);
    const conversationId = await directWith(request, me, yui);

    await page.goto(`/chat/${conversationId}`);
    await page.getByRole("button", { name: "追加する" }).click();
    await page.getByRole("menuitem", { name: "ミニアプリ" }).click();
    await page.getByTestId("mini-app-search").fill(name);
    const item = page.getByTestId("mini-app-store-item");
    await expect(item).toHaveCount(1);
    await item.click();

    const card = page.getByTestId("mini-app-card");
    await expect(card).toContainText(name);
    await expect(card).toHaveAttribute("href", new RegExp(`/miniapps/${appId}\\?`));
    // The message is nothing but the link: its card alone, no address above it.
    await expect(page.getByText(`/miniapps/${appId}`, { exact: false })).toHaveCount(0);
    // And the list says which app it was, not where it lives.
    await page.goto("/chat");
    await expect(
      page.getByTestId("conversation-row").filter({ hasText: yui.displayName }),
    ).toContainText(`あなた: ✨ ミニアプリ: ${name}`);
  });
});
