import { activity, photo, publicNote, startFediverse } from "./fediverse";
import { adminAccount, expect as baseExpect, rpc, signInAs, test } from "./support";

// Following an account on another server: found by address, followed, and
// its public post in the following timeline, marked as from elsewhere, without
// the markup it was sent with, its picture and avatar from this server. The other server is a stand-in on this
// machine (see `fediverse.ts`), so this runs only where the API federates
// and may reach loopback.

const expect = baseExpect.configure({ timeout: 20_000 });
const FEDERATION = "tokuly.federation.v1.FederationService";
const API_URL = process.env.TOKULY_E2E_API_URL;

test("an account elsewhere is found, followed, and its post reaches the following timeline", async ({
  page,
  request,
  me,
  baseURL,
}) => {
  test.skip(!API_URL, "needs TOKULY_E2E_API_URL: an API on this machine that federates");
  const settings = await rpc<{ settings: { unavailableReason?: string } }>(
    request,
    `${FEDERATION}/GetFederationSettings`,
    {},
    me,
  );
  test.skip(
    settings.settings.unavailableReason === "FEDERATION_UNAVAILABLE_REASON_SERVER",
    "the server does not federate",
  );
  await rpc(request, `${FEDERATION}/UpdateFederationSettings`, { enabled: true }, me);
  const fediverse = await startFediverse(API_URL ?? "", new URL(baseURL ?? "").host);
  try {
    await signInAs(page, me);
    await page.goto("/settings/federation");
    await page
      .getByRole("textbox", { name: "ほかのサーバーのアカウントを探す" })
      .fill(`@bob@${fediverse.host}`);
    await page.getByRole("button", { name: "探す" }).click();
    const card = page.getByTestId("remote-account").first();
    await expect(card).toContainText(`@bob@${fediverse.host}`);
    await expect(card).toContainText("ほかのサーバーからこんにちは");
    await expect(card).not.toContainText("alert");
    // Its avatar, header and emoji come from this server's image proxy; its fields are shown.
    const found = await rpc<{
      account: {
        avatar?: { url: string };
        header?: { url: string };
        fields: { name: string; value: string }[];
        emojis: { name: string; image?: { url: string } }[];
      };
    }>(request, `${FEDERATION}/LookUpRemoteAccount`, { address: `@bob@${fediverse.host}` }, me);
    expect(found.account.avatar?.url).toMatch(/\/media\/link-image\//);
    expect(found.account.header?.url).toMatch(/\/media\/link-image\//);
    expect(found.account.fields).toEqual([
      { name: "好きなもの", value: "夕焼け :sunset:" },
      { name: "Web", value: "example.org" },
    ]);
    expect(found.account.emojis.map((emoji) => emoji.name)).toEqual(["sunset"]);
    expect(found.account.emojis[0]?.image?.url).toMatch(/\/media\/link-image\//);
    await expect(card.getByTestId("remote-fields")).toContainText("好きなもの");
    await expect(card.locator(`img[src*="${fediverse.host}"]`)).toHaveCount(0);
    // It can be reported like an account here.
    await card.getByRole("button", { name: "通報する" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText(`@bob@${fediverse.host}`);
    await dialog.getByRole("radio", { name: /スパム/ }).click();
    await dialog.getByRole("button", { name: "通報する" }).click();
    await expect(page.getByText("通報を受け付けたよ")).toBeVisible();
    await card.getByRole("button", { name: "フォローする" }).click();
    await expect(card.getByRole("button", { name: "承認待ち" })).toBeVisible();

    // The Follow arrives signed; bob's server accepts and posts.
    await expect
      .poll(() => fediverse.received.find((received) => received.type === "Follow"))
      .toBeTruthy();
    const follow = fediverse.received.find((received) => received.type === "Follow");
    expect(await fediverse.post("bob", activity(fediverse, "bob", "Accept", follow))).toBe(202);
    const note = {
      ...publicNote(
        fediverse,
        "bob",
        '<p>ほかのサーバーから<b>やっほー</b>!<script>alert(1)</script> <a href="https://example.org/">リンク</a></p>',
      ),
      attachment: [photo(fediverse, "夕焼けの山")],
    };
    expect(await fediverse.post("bob", activity(fediverse, "bob", "Create", note))).toBe(202);

    await page.goto("/notes?tab=following");
    const post = page.getByTestId("remote-note").first();
    await expect(post).toContainText("ほかのサーバーからやっほー!");
    await expect(post).toContainText("ほかのサーバー");
    await expect(post).toContainText(`@bob@${fediverse.host}`);
    await expect(post).not.toContainText("alert");
    await expect(post.getByRole("link", { name: "リンク" })).toHaveAttribute(
      "href",
      "https://example.org/",
    );
    // Pictures come from this server's image proxy, never from bob's (the
    // proxy does not reach the stand-in on loopback: the description stays).
    await expect(post).toContainText("夕焼けの山");
    await expect(post.locator(`img[src*="${fediverse.host}"]`)).toHaveCount(0);
    const timeline = await rpc<{
      entries: { note: { remote?: { images: { image: { url: string }; alt: string }[] } } }[];
    }>(request, "tokuly.notes.v1.NoteService/GetFollowingTimeline", {}, me);
    const images = timeline.entries[0]?.note.remote?.images ?? [];
    expect(images.map((image) => image.alt)).toEqual(["夕焼けの山"]);
    expect(images[0]?.image.url).toMatch(/\/media\/link-image\//);
    // Read-only: no like or renote here.
    await expect(post.getByRole("button", { name: /いいね/ })).toHaveCount(0);
  } finally {
    await fediverse.close();
  }
});

/** Skips unless the API on this machine federates and may reach loopback. */
async function needsFederation(request: Parameters<typeof rpc>[0], me: Parameters<typeof rpc>[3]) {
  test.skip(!API_URL, "needs TOKULY_E2E_API_URL: an API on this machine that federates");
  const settings = await rpc<{ settings: { unavailableReason?: string } }>(
    request,
    `${FEDERATION}/GetFederationSettings`,
    {},
    me,
  );
  test.skip(
    settings.settings.unavailableReason === "FEDERATION_UNAVAILABLE_REASON_SERVER",
    "the server does not federate",
  );
}

test("a like from elsewhere counts on the note, and staff can suspend its server", async ({
  page,
  request,
  me,
  baseURL,
}, testInfo) => {
  // The staff decision is one per server: one browser size makes it.
  test.skip(testInfo.project.name !== "desktop", "a server's policy is global");
  await needsFederation(request, me);
  await rpc(request, `${FEDERATION}/UpdateFederationSettings`, { enabled: true }, me);
  const fediverse = await startFediverse(API_URL ?? "", new URL(baseURL ?? "").host);
  try {
    const rules = await rpc<{ version: number }>(
      request,
      "tokuly.notes.v1.NoteService/GetNoteRules",
      {},
      me,
    );
    await rpc(
      request,
      "tokuly.notes.v1.NoteService/AgreeToNoteRules",
      { version: rules.version },
      me,
    );
    const { note } = await rpc<{ note: { id: string } }>(
      request,
      "tokuly.notes.v1.NoteService/CreateNote",
      { text: "ほかのサーバーにも届くかな?", visibility: "VISIBILITY_PUBLIC" },
      me,
    );
    const noteUrl = `${new URL(baseURL ?? "").origin}/ap/notes/${note.id}`;
    // The note is published to other servers by a worker a moment later: like until it counts.
    await expect
      .poll(async () => {
        await fediverse.post("bob", activity(fediverse, "bob", "Like", noteUrl));
        const got = await rpc<{ note: { counters?: { likeCount?: string } } }>(
          request,
          "tokuly.notes.v1.NoteService/GetNote",
          { noteId: note.id },
          me,
        );
        return got.note.counters?.likeCount ?? "0";
      })
      .toBe("1");
    await signInAs(page, me);
    await page.goto(`/notes/${note.id}`);
    await expect(page.getByTestId("note").first()).toContainText("1");

    // A moderator suspends bob's server: the like goes with it.
    const admin = await adminAccount(request);
    await signInAs(page, admin);
    await page.goto("/admin/federation");
    await page.getByRole("textbox", { name: "ホストで探す" }).fill(fediverse.host);
    const row = page.getByTestId("instance").filter({ hasText: fediverse.host });
    await row.getByRole("button", { name: "変更" }).click();
    await page.getByRole("radio", { name: /停止/ }).check();
    await page.getByRole("textbox", { name: /理由/ }).fill("テスト用のサーバー");
    await page.getByRole("button", { name: "決める" }).click();
    await expect(row).toContainText("停止");
    await expect(page.getByTestId("instance-action").first()).toContainText("テスト用のサーバー");
    const after = await rpc<{ note: { counters?: { likeCount?: string } } }>(
      request,
      "tokuly.notes.v1.NoteService/GetNote",
      { noteId: note.id },
      me,
    );
    expect(after.note.counters?.likeCount ?? "0").toBe("0");
  } finally {
    await fediverse.close();
  }
});
