import { expect, test } from "@playwright/test";
import {
  createAccount,
  createChannel,
  goLive,
  grantCoins,
  hasFfmpeg,
  rpc,
  signIn,
} from "./helpers";

test("a streamer on air sees who is watching and the gifts as they come in", async ({
  page,
  request,
}) => {
  test.skip(!hasFfmpeg(), "needs ffmpeg");
  const streamer = await createAccount(request, "audience");
  await createChannel(request, streamer, "視聴者てすと");
  const fan = await createAccount(request, "fan");
  await grantCoins(request, fan);
  const { streamId, stop } = await goLive(request, streamer, "みんな来てね");
  try {
    // The fan's player says they are watching.
    await rpc(
      request,
      "tokuly.live.v1.LiveStreamService/ReportWatching",
      { streamId, clientId: fan.handle },
      fan,
    );
    await signIn(page, request, streamer);
    await page.locator(`[data-testid="stream-row"][data-stream-id="${streamId}"]`).click();

    await page.getByRole("tab", { name: "視聴者" }).click();
    const viewers = page.getByTestId("viewers");
    await expect(viewers).toContainText(`@${fan.handle}`);
    await expect(viewers.getByTestId("viewers-total")).toContainText("ログイン中 1人");

    // A gift arrives while the list is open: it is read again with the push.
    await page.getByRole("tab", { name: "ギフト" }).click();
    await expect(page.getByText("まだギフトは届いていないよ")).toBeVisible();
    await rpc(
      request,
      "tokuly.live.v1.LiveGiftService/SendGift",
      { streamId, coins: 50, message: "がんばって！", idempotencyKey: `gift-${fan.handle}` },
      fan,
    );
    const gift = page.getByTestId("gift-row");
    await expect(gift).toContainText("fan");
    await expect(gift).toContainText("がんばって！");
    await expect(page.getByTestId("gifts-total")).toContainText("50");

    // The chat is where it was, and has the gift's line too.
    await page.getByRole("tab", { name: "チャット" }).click();
    await expect(page.getByTestId("chat-line").filter({ hasText: "がんばって！" })).toBeVisible();
  } finally {
    await stop();
  }
});
