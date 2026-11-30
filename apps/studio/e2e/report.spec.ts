import { expect, test } from "@playwright/test";
import { createAccount, createChannel, goLive, hasFfmpeg, rpc, signIn } from "./helpers";

test("a streamer reads how an ended stream went", async ({ page, request }) => {
  // The stream goes on air from a real encoder: ffmpeg's test pattern over RTMP.
  test.skip(!hasFfmpeg(), "needs ffmpeg");
  const streamer = await createAccount(request, "report");
  await createChannel(request, streamer, "ふりかえりてすと");
  const viewer = await createAccount(request, "watcher");
  const { streamId, stop } = await goLive(request, streamer, "ふりかえり用の配信");
  try {
    // One line of chat; then the end.
    await rpc(
      request,
      "tokuly.live.v1.LiveChatService/SendChatMessage",
      { streamId, text: "おつかれさま！" },
      viewer,
    );
    await rpc(request, "tokuly.live.v1.LiveStreamService/EndStream", { streamId }, streamer);
  } finally {
    await stop();
  }

  await signIn(page, request, streamer);
  await page.locator(`[data-testid="stream-row"][data-stream-id="${streamId}"]`).click();
  const report = page.getByTestId("report");
  await expect(report).toContainText("配信のふりかえり");
  await expect(report.getByTestId("report-chat")).toContainText("1");
  await expect(report.getByTestId("report-peak")).toBeVisible();
  // How to broadcast (the app or an encoder) is gone with the stream.
  await expect(page.getByTestId("broadcast")).toHaveCount(0);
});
