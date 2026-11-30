import { expect, test } from "@playwright/test";
import { channelOf, createAccount, createChannel, rpc, signIn } from "./helpers";

test("a streamer adds an OBS widget, copies its URL and sees a test alert in its preview", async ({
  page,
  request,
}) => {
  const streamer = await createAccount(request, "obs");
  await createChannel(request, streamer, "ウィジェットてすと");
  await signIn(page, request, streamer);
  // The widget's page reads itself once on load and again once its realtime subscription is in
  // place (`onSubscribed`): only from the second read on does a test alert reach it.
  let widgetReads = 0;
  page.on("response", (response) => {
    if (response.url().endsWith("/tokuly.live.v1.OverlayService/GetOverlay")) widgetReads += 1;
  });

  await page.getByRole("button", { name: "OBSオーバーレイ" }).click();
  await expect(page.getByText("ウィジェットはまだないよ")).toBeVisible();
  await page.getByRole("button", { name: "ウィジェットを追加" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: /アラート/ }).click();
  await dialog.getByRole("button", { name: "追加する" }).click();

  // The URL is a secret: hidden, but it copies whole.
  const editor = page.getByTestId("overlay-editor");
  await expect(editor).toBeVisible();
  await expect(page.getByTestId("overlay-url-value")).not.toContainText("/overlay/");
  await editor.getByRole("button", { name: "OBSに貼りつけるURLをコピー" }).click();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toContain("/overlay/");

  // The preview is the widget's own page, the one OBS shows; a test alert pops up in it.
  await expect(page.getByTestId("overlay-preview")).toHaveAttribute("src", copied);
  const preview = page.frameLocator('[data-testid="overlay-preview"]');
  await expect(preview.getByTestId("overlay-root")).toBeAttached();
  await expect.poll(() => widgetReads, { timeout: 30_000 }).toBeGreaterThanOrEqual(2);
  await editor.getByRole("button", { name: "ギフトをテスト" }).click();
  await expect(page.getByText("テストアラートを 1個のアラートに送りました")).toBeVisible();
  await expect(preview.getByText(/コイン/)).toBeVisible();

  // Its options are kept.
  await editor.getByLabel("表示する秒数").fill("12");
  await editor.getByRole("button", { name: "保存する" }).click();
  await expect(page.getByText("ウィジェットを保存しました")).toBeVisible();
  const read = await rpc<{ overlays: { settings: { alertBox: { durationSeconds?: number } } }[] }>(
    request,
    "tokuly.live.v1.OverlayService/ListOverlays",
    { channelId: await channelOf(request, streamer) },
    streamer,
  );
  expect(read.overlays[0]?.settings.alertBox.durationSeconds).toBe(12);
});
