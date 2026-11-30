import { expect, test } from "@playwright/test";
import {
  createAccount,
  createChannel,
  goLive,
  hasFfmpeg,
  signIn,
  streamStatus,
  suffix,
} from "./helpers";

test("a streamer on air raids another stream, which ends theirs", async ({ page, request }) => {
  test.skip(!hasFfmpeg(), "needs ffmpeg");
  const streamer = await createAccount(request, "raider");
  await createChannel(request, streamer, "レイドする側");
  const other = await createAccount(request, "target");
  await createChannel(request, other, "レイドされる側");
  const ours = await goLive(request, streamer, "そろそろおわりの配信");
  // Other tests' streams may be on air too: this one is picked by a title of its own.
  const target = `これからが本番の配信 ${suffix()}`;
  const theirs = await goLive(request, other, target);
  try {
    await signIn(page, request, streamer);
    await page.locator(`[data-testid="stream-row"][data-stream-id="${ours.streamId}"]`).click();
    await page.getByRole("button", { name: "レイドする" }).click();
    const dialog = page.getByRole("dialog", { name: "レイド" });
    await dialog.getByRole("button", { name: new RegExp(target) }).click();
    await dialog.getByRole("button", { name: "レイドして終了する" }).click();
    await expect(page.getByText(/レイドされる側 に \d+人でレイドしました！/)).toBeVisible();
    // The studio shows it ended at once (3 = STREAM_STATUS_ENDED), as the server says.
    await expect(page.getByTestId("stream-view")).toHaveAttribute("data-status", "3");
    expect(await streamStatus(request, streamer, ours.streamId)).toBe("STREAM_STATUS_ENDED");
  } finally {
    await ours.stop();
    await theirs.stop();
  }
});
