import { expect, test } from "@playwright/test";
import { createAccount, createChannel, rpc, signIn } from "./helpers";

test("a streamer edits a scheduled stream's title, description and start", async ({
  page,
  request,
}) => {
  const streamer = await createAccount(request, "edit");
  await createChannel(request, streamer, "へんしゅうてすと");
  await signIn(page, request, streamer);

  await page.getByRole("button", { name: "配信を作る" }).click();
  const create = page.getByRole("dialog");
  await create.getByLabel("タイトル").fill("はじめのタイトル");
  await create.getByLabel("日時を決めて予約する").check();
  await create.getByRole("button", { name: "配信を予約する" }).click();
  await expect(page.getByTestId("stream-view")).toBeVisible();
  const streamId =
    (await page.getByTestId("stream-row").first().getAttribute("data-stream-id")) ?? "";

  await page.getByRole("button", { name: "配信を編集" }).click();
  const form = page.getByTestId("edit-stream");
  await expect(form.getByLabel("タイトル")).toHaveValue("はじめのタイトル");
  await form.getByLabel("タイトル").fill("金曜の夜はまったり雑談！");
  await form.getByLabel("説明").fill("ゆるっと話します。");
  // A week from now at 21:30 in Tokyo (the tests' time zone, UTC+9), within the year the server takes.
  const day = new Date(Date.now() + 7 * 86_400_000 + 9 * 3_600_000).toISOString().slice(0, 10);
  await form.getByLabel("開始日時").fill(`${day}T21:30`);
  await form.getByRole("button", { name: "保存する" }).click();
  await expect(page.getByText("配信を保存しました")).toBeVisible();
  await expect(page.getByRole("heading", { name: "金曜の夜はまったり雑談！" })).toBeVisible();

  type Read = {
    stream: { description?: string; summary: { title: string; scheduledAt?: string } };
  };
  const read = () =>
    rpc<Read>(request, "tokuly.live.v1.LiveStreamService/GetStream", { streamId }, streamer);
  const saved = await read();
  expect(saved.stream.summary.title).toBe("金曜の夜はまったり雑談！");
  expect(saved.stream.description).toBe("ゆるっと話します。");
  expect(saved.stream.summary.scheduledAt).toBe(`${day}T12:30:00Z`);

  // The planned start can be taken away again.
  await page.getByRole("button", { name: "配信を編集" }).click();
  await form.getByLabel("日時を決めて予約する").uncheck();
  await form.getByRole("button", { name: "保存する" }).click();
  await expect.poll(async () => (await read()).stream.summary.scheduledAt).toBeUndefined();
});

test("editing only the title leaves a planned start as it was", async ({ page, request }) => {
  const streamer = await createAccount(request, "keepstart");
  const channelId = await createChannel(request, streamer, "よていてすと");
  // A start with seconds, as an API client may set it: the dialog's field shows minutes only.
  const at = new Date(Math.floor(Date.now() / 60_000) * 60_000 + 2 * 3_600_000 + 30_000);
  const { stream } = await rpc<{ stream: { summary: { id: string } } }>(
    request,
    "tokuly.live.v1.LiveStreamService/CreateStream",
    {
      channelId,
      title: "予約したタイトル",
      visibility: "VISIBILITY_PUBLIC",
      scheduledAt: at.toISOString(),
    },
    streamer,
  );
  await signIn(page, request, streamer);
  await page.getByTestId("stream-row").first().click();

  await page.getByRole("button", { name: "配信を編集" }).click();
  const form = page.getByTestId("edit-stream");
  await form.getByLabel("タイトル").fill("ちょっと遅れます！");
  await form.getByRole("button", { name: "保存する" }).click();
  await expect(page.getByText("配信を保存しました")).toBeVisible();

  const read = await rpc<{ stream: { summary: { title: string; scheduledAt?: string } } }>(
    request,
    "tokuly.live.v1.LiveStreamService/GetStream",
    { streamId: stream.summary.id },
    streamer,
  );
  expect(read.stream.summary.title).toBe("ちょっと遅れます！");
  expect(read.stream.summary.scheduledAt).toBe(at.toISOString().replace(".000Z", "Z"));
});
