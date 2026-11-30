import { expect, test } from "@playwright/test";
import { createAccount, createChannel, rpc, signIn } from "./helpers";

test("a streamer makes a stream, sees its key and moderates the chat", async ({
  page,
  request,
}) => {
  const streamer = await createAccount(request, "studio");
  await createChannel(request, streamer, "スタジオてすと");
  const viewer = await createAccount(request, "viewer");

  // Signing in: the studio shows a code, the streamer's browser approves it.
  await signIn(page, request, streamer);

  // A new stream, and what OBS needs: the key stays masked until asked for.
  await page.getByRole("button", { name: "配信を作る" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("タイトル").fill("Studio からの配信テスト");
  await dialog.getByRole("button", { name: "配信を作る" }).click();
  await expect(page.getByTestId("stream-view")).toBeVisible();
  const key = page.getByTestId("stream-key-value");
  await expect(key).toHaveText("••••••••••••");
  await page.getByRole("button", { name: "ストリームキーを表示" }).click();
  await expect(key).not.toHaveText("••••••••••••");

  // A viewer's line arrives live; the streamer pins it, then deletes it.
  const streamId =
    (await page.getByTestId("stream-row").first().getAttribute("data-stream-id")) ?? "";
  await rpc(
    request,
    "tokuly.live.v1.LiveChatService/SendChatMessage",
    { streamId, text: "こんばんは！" },
    viewer,
  );
  const line = page.getByTestId("chat-line").filter({ hasText: "こんばんは！" });
  await expect(line).toBeVisible();
  await line.hover();
  await line.getByRole("button", { name: "いちばん上に固定する" }).click();
  await expect(page.getByTestId("pinned-line")).toContainText("こんばんは！");
  await line.hover();
  await line.getByRole("button", { name: "メッセージを削除" }).click();
  await expect(line).toHaveCount(0);
  await expect(page.getByTestId("pinned-line")).toHaveCount(0);

  // Slow mode, as the stream's page reads it back.
  await page.getByTestId("slow-mode").selectOption({ label: "30秒" });
  await expect(page.getByText("チャットの設定を保存しました")).toBeVisible();
  const read = await rpc<{ stream: { chat: { slowModeSeconds?: number } } }>(
    request,
    "tokuly.live.v1.LiveStreamService/GetStream",
    { streamId },
    streamer,
  );
  expect(read.stream.chat.slowModeSeconds).toBe(30);
});
