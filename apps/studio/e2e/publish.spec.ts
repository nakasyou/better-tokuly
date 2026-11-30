import { expect, test } from "@playwright/test";
import { createAccount, createChannel, rpc, signIn, streamStatus } from "./helpers";

// Chrome's fake devices stand in for the camera and the microphone (a test pattern, a beep), and
// no permission prompt appears. Launch options replace the configuration's, so its flag is repeated.
test.use({
  launchOptions: {
    args: [
      "--disable-dev-shm-usage",
      "--use-fake-device-for-media-stream",
      "--use-fake-ui-for-media-stream",
    ],
  },
});

test("a streamer goes live from the studio itself, without an encoder, and stops sending", async ({
  page,
  request,
}) => {
  test.setTimeout(120_000);
  const streamer = await createAccount(request, "fromapp");
  await createChannel(request, streamer, "アプリ配信てすと");
  const created = await rpc<{ stream: { summary: { id: string } } }>(
    request,
    "tokuly.live.v1.LiveStreamService/CreateStream",
    { title: "アプリから配信" },
    streamer,
  );
  const streamId = created.stream.summary.id;
  await signIn(page, request, streamer);
  await page.locator(`[data-testid="stream-row"][data-stream-id="${streamId}"]`).click();

  // OBS stays the default; the app is one click away.
  const broadcast = page.getByTestId("broadcast");
  await expect(broadcast.getByTestId("stream-key-value")).toBeVisible();
  await broadcast.getByRole("button", { name: "このアプリで配信" }).click();
  const panel = page.getByTestId("publish-panel");
  await expect(panel.getByTestId("publish-preview")).toBeVisible();
  const send = panel.getByRole("button", { name: "映像を送る" });
  await expect(send).toBeEnabled({ timeout: 20_000 });
  await send.click();
  await expect(panel).toHaveAttribute("data-phase", "publishing", { timeout: 30_000 });
  // The picture reaches the media server: the stream goes on air by itself (auto-start).
  await expect
    .poll(() => streamStatus(request, streamer, streamId), { timeout: 45_000 })
    .toBe("STREAM_STATUS_LIVE");
  // The method cannot change while sending.
  await broadcast.getByRole("button", { name: "OBS・配信ソフト" }).click();
  await expect(page.getByText("先に送信を止めてね")).toBeVisible();

  await panel.getByRole("button", { name: "送信を止める" }).click();
  await expect(panel).toHaveAttribute("data-phase", "idle");
  await rpc(request, "tokuly.live.v1.LiveStreamService/EndStream", { streamId }, streamer);
});
