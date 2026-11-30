import { expect, test } from "@playwright/test";
import { createAccount, createChannel, signIn } from "./helpers";

test("a streamer signs in with a code from their browser, and signs out again", async ({
  page,
  request,
}) => {
  const streamer = await createAccount(request, "signin");
  await createChannel(request, streamer, "ログインてすと");
  // The studio shows a code; the streamer's browser approves it.
  await signIn(page, request, streamer);

  await page.getByRole("button", { name: "ログアウト" }).click();
  await expect(page.getByRole("button", { name: "ブラウザでログイン" })).toBeVisible();
});
