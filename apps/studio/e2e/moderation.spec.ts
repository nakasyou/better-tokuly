import { expect, test } from "@playwright/test";
import { createAccount, createChannel, rpc, signIn, userIdOf } from "./helpers";

test("a streamer appoints a moderator, lifts a ban and keeps banned words", async ({
  page,
  request,
}) => {
  const streamer = await createAccount(request, "mods");
  const channelId = await createChannel(request, streamer, "モデレーションてすと");
  // A moderator has to be a subscriber (or a friend); the banned one is just anyone.
  const helper = await createAccount(request, "helper");
  await rpc(request, "tokuly.video.v1.ChannelService/Subscribe", { channelId }, helper);
  const troll = await createAccount(request, "troll");
  await rpc(
    request,
    "tokuly.live.v1.LiveChatService/RestrictChatUser",
    { channelId, userId: await userIdOf(request, troll), reason: "荒らし" },
    streamer,
  );
  await signIn(page, request, streamer);
  await page.getByRole("button", { name: "チャットの管理" }).click();
  const view = page.getByTestId("moderation");

  // A moderator, appointed by handle.
  await view.getByLabel("ハンドル").fill(`@${helper.handle}`);
  await view.getByRole("button", { name: "任命する" }).click();
  await expect(view.getByTestId("moderators")).toContainText(`@${helper.handle}`);
  const moderators = await rpc<{ moderators: { user: { handle: string } }[] }>(
    request,
    "tokuly.live.v1.LiveChatService/ListModerators",
    { channelId },
    streamer,
  );
  expect(moderators.moderators.map((moderator) => moderator.user.handle)).toEqual([helper.handle]);

  // The ban, with its reason; lifted.
  const restrictions = view.getByTestId("restrictions");
  await expect(restrictions).toContainText("BAN（無期限） · 荒らし");
  await restrictions.getByRole("button", { name: "解除する" }).click();
  await expect(page.getByText("制限を解除しました")).toBeVisible();
  await expect(view.getByText("制限中の人はいません。平和だね！")).toBeVisible();

  // Banned words: two added, one taken away again.
  for (const word of ["ばか", "spam"]) {
    await view.getByRole("textbox", { name: "ワード", exact: true }).fill(word);
    await view.getByRole("button", { name: "追加", exact: true }).click();
    await expect(view.getByTestId("banned-words")).toContainText(word);
  }
  await view.getByRole("button", { name: "「ばか」を削除" }).click();
  await expect(view.getByTestId("banned-words")).not.toContainText("ばか");
  const words = await rpc<{ words?: string[] }>(
    request,
    "tokuly.live.v1.LiveChatService/GetBannedWords",
    { channelId },
    streamer,
  );
  expect(words.words).toEqual(["spam"]);
});
