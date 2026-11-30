/**
 * What the studio's end-to-end tests share: calls to the server the page
 * talks to (`VITE_TOKULY_URL`, through which the tests also arrange their
 * state), accounts and channels, signing in the way a person does, and a
 * stream put on air from a real encoder.
 */
import { spawn, spawnSync } from "node:child_process";
import { type APIRequestContext, expect, type Page } from "@playwright/test";

const API = `${(process.env.VITE_TOKULY_URL ?? "http://localhost:3000").replace(/\/+$/, "")}/api`;

export interface Account {
  handle: string;
  accessToken: string;
}

export async function rpc<T>(
  request: APIRequestContext,
  procedure: string,
  body: object,
  as?: Account,
): Promise<T> {
  const response = await request.post(`${API}/${procedure}`, {
    data: body,
    headers: {
      "content-type": "application/json",
      ...(as ? { authorization: `Bearer ${as.accessToken}` } : {}),
    },
  });
  if (!response.ok())
    throw new Error(`${procedure}: ${response.status()} ${await response.text()}`);
  return (await response.json()) as T;
}

export const suffix = () =>
  `${Date.now().toString(36).slice(-5)}${Math.random().toString(36).slice(2, 5)}`;

/** A new account; its display name is `name`, its handle `name` with a unique suffix. */
export async function createAccount(request: APIRequestContext, name: string): Promise<Account> {
  const handle = `${name}_${suffix()}`;
  const auth = await rpc<{ accessToken: string }>(
    request,
    "tokuly.identity.v1.AuthService/SignUp",
    {
      email: `${handle}@e2e.tokuly.test`,
      password: "correct horse battery",
      handle,
      displayName: name,
      birthdate: "2000-04-02",
      acceptTerms: true,
    },
  );
  return { handle, accessToken: auth.accessToken };
}

/** Makes `as` a channel called `name`; returns its ID. */
export async function createChannel(
  request: APIRequestContext,
  as: Account,
  name: string,
): Promise<string> {
  const created = await rpc<{ channel: { summary: { id: string } } }>(
    request,
    "tokuly.video.v1.ChannelService/CreateChannel",
    { handle: `ch_${suffix()}`, name },
    as,
  );
  return created.channel.summary.id;
}

/** The ID of the first channel of `as`. */
export async function channelOf(request: APIRequestContext, as: Account): Promise<string> {
  const mine = await rpc<{ channels: { summary: { id: string } }[] }>(
    request,
    "tokuly.video.v1.ChannelService/ListMyChannels",
    {},
    as,
  );
  return mine.channels[0]?.summary.id ?? "";
}

/** The user ID of `as`. */
export async function userIdOf(request: APIRequestContext, as: Account): Promise<string> {
  const read = await rpc<{ profile: { user: { id: string } } }>(
    request,
    "tokuly.identity.v1.ProfileService/GetProfile",
    { handle: as.handle },
    as,
  );
  return read.profile.user.id;
}

/** Signs in the way a person does: the studio shows a code, their browser approves it. */
export async function signIn(page: Page, request: APIRequestContext, as: Account) {
  await page.goto("/");
  await page.getByRole("button", { name: "ブラウザでログイン" }).click();
  const code = (await page.getByTestId("user-code").textContent())?.trim() ?? "";
  expect(code).not.toBe("");
  await rpc(
    request,
    "tokuly.identity.v1.AuthService/ApproveDeviceLogin",
    { userCode: code, approve: true },
    as,
  );
  await expect(page.getByText(`${as.handle.split("_")[0]} でログイン中`)).toBeVisible();
}

/** Whether this machine has ffmpeg, the encoder `goLive` uses (`test.skip` the test without it). */
export const hasFfmpeg = () => spawnSync("ffmpeg", ["-version"]).status === 0;

/**
 * Makes a public stream of `as` and puts it on air from a real encoder
 * (ffmpeg's test pattern over RTMP). `stop` cuts the encoder and ends the
 * stream (if it still runs), so that no stream of a test stays listed as on
 * air for the next one.
 */
export async function goLive(
  request: APIRequestContext,
  as: Account,
  title: string,
): Promise<{ streamId: string; stop(): Promise<void> }> {
  const created = await rpc<{ stream: { summary: { id: string } } }>(
    request,
    "tokuly.live.v1.LiveStreamService/CreateStream",
    { title },
    as,
  );
  const streamId = created.stream.summary.id;
  const ingest = await rpc<{ ingest: { rtmpUrl: string } }>(
    request,
    "tokuly.live.v1.LiveStreamService/GetIngestInfo",
    { streamId },
    as,
  );
  const encoder = spawn(
    "ffmpeg",
    [
      ...["-loglevel", "quiet", "-re"],
      ...["-f", "lavfi", "-i", "testsrc=size=640x360:rate=30"],
      ...["-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency", "-g", "60"],
      ...["-f", "flv", ingest.ingest.rtmpUrl],
    ],
    { stdio: "ignore" },
  );
  const stop = async () => {
    encoder.kill();
    await rpc(request, "tokuly.live.v1.LiveStreamService/EndStream", { streamId }, as).catch(
      () => {},
    );
  };
  try {
    // On air by itself once the video arrives (auto-start).
    await expect
      .poll(async () => await streamStatus(request, as, streamId), { timeout: 45_000 })
      .toBe("STREAM_STATUS_LIVE");
  } catch (error) {
    await stop();
    throw error;
  }
  return { streamId, stop };
}

/** A stream's status as the server has it (`STREAM_STATUS_LIVE`, ...). */
export async function streamStatus(
  request: APIRequestContext,
  as: Account,
  streamId: string,
): Promise<string> {
  const read = await rpc<{ stream: { summary: { status: string } } }>(
    request,
    "tokuly.live.v1.LiveStreamService/GetStream",
    { streamId },
    as,
  );
  return read.stream.summary.status;
}

/** Gives `to` 100 coins: buys the seeded 100-coin package with the development payment provider. */
export async function grantCoins(request: APIRequestContext, to: Account): Promise<void> {
  const shop = await rpc<{ packages: { id: string; sku: string }[] }>(
    request,
    "tokuly.wallet.v1.WalletService/ListCoinPackages",
    {},
    to,
  );
  const hundred = shop.packages.find((candidate) => candidate.sku === "coins_100");
  expect(hundred, "the seeded coins_100 package").toBeTruthy();
  await rpc(
    request,
    "tokuly.wallet.v1.WalletService/StartPurchase",
    { packageId: hundred?.id },
    to,
  );
}
