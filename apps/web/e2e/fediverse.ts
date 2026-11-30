import { createHash, generateKeyPairSync, randomUUID, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import http from "node:http";
import type { AddressInfo } from "node:net";

/**
 * A server of the fediverse on this machine, as the federation tests need
 * one: WebFinger, an actor with its own key, an inbox that keeps what
 * arrives, pictures (an avatar, a photo), and signed posts to the app's
 * inboxes (draft-cavage HTTP Signatures, RSA-SHA256, as Mastodon and
 * Misskey sign).
 *
 * The API reaches it on loopback, so it only works against an API on this
 * machine started with `TOKULY_FEDERATION_ENABLED=true` and
 * `TOKULY_FEDERATION_ALLOW_LOOPBACK=true`; `TOKULY_E2E_API_URL` is where it
 * posts (the API itself: the web dev server does not forward `/ap`). Its
 * pictures are handed out through the API's image proxy, which never
 * fetches from loopback, so they do not show.
 */
export interface Fediverse {
  host: string;
  actor(name: string): string;
  /** Activities that arrived, oldest first. */
  received: Record<string, unknown>[];
  /** Posts `activity` to the app's shared inbox, signed as `name`. */
  post(name: string, activity: Record<string, unknown>): Promise<number>;
  close(): Promise<void>;
}

const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const PUBLIC_PEM = publicKey.export({ type: "spki", format: "pem" }).toString();
const PICTURES: Record<string, Buffer> = {
  "/avatar.jpg": readFileSync(new URL("./fixtures/remote-avatar.jpg", import.meta.url)),
  "/photo.jpg": readFileSync(new URL("./fixtures/remote-photo.jpg", import.meta.url)),
  "/emoji.png": readFileSync(new URL("./fixtures/remote-emoji.png", import.meta.url)),
};

export async function startFediverse(apiUrl: string, appHost: string): Promise<Fediverse> {
  const received: Record<string, unknown>[] = [];
  let base = "";
  const actor = (name: string) => `${base}/users/${name}`;
  const server = http.createServer((incoming, outgoing) => {
    let raw = "";
    incoming.on("data", (chunk) => {
      raw += chunk;
    });
    incoming.on("end", () => {
      const url = new URL(incoming.url ?? "/", base);
      const json = (body: unknown, type = "application/activity+json") => {
        outgoing.setHeader("content-type", type);
        outgoing.end(JSON.stringify(body));
      };
      if (url.pathname === "/.well-known/webfinger") {
        const name = url.searchParams.get("resource")?.match(/^acct:([^@]+)@/)?.[1] ?? "";
        return json(
          {
            subject: url.searchParams.get("resource"),
            links: [{ rel: "self", type: "application/activity+json", href: actor(name) }],
          },
          "application/jrd+json",
        );
      }
      const picture = PICTURES[url.pathname];
      if (picture) {
        outgoing.setHeader("content-type", "image/jpeg");
        return outgoing.end(picture);
      }
      const name = url.pathname.match(/^\/users\/([^/]+)(\/inbox)?$/);
      if (name && incoming.method === "POST") {
        received.push(JSON.parse(raw || "{}") as Record<string, unknown>);
        outgoing.statusCode = 202;
        return outgoing.end();
      }
      if (name?.[1]) {
        return json({
          "@context": ["https://www.w3.org/ns/activitystreams", "https://w3id.org/security/v1"],
          id: actor(name[1]),
          type: "Person",
          preferredUsername: name[1],
          name: `${name[1]} :sunset: 🌏`,
          summary: "<p>ほかのサーバーから<script>alert(1)</script>こんにちは</p>",
          inbox: `${actor(name[1])}/inbox`,
          url: `${base}/@${name[1]}`,
          icon: { type: "Image", mediaType: "image/jpeg", url: `${base}/avatar.jpg` },
          image: { type: "Image", mediaType: "image/jpeg", url: `${base}/photo.jpg` },
          attachment: [
            { type: "PropertyValue", name: "好きなもの", value: "夕焼け :sunset:" },
            {
              type: "PropertyValue",
              name: "Web",
              value: '<a href="https://example.org/">example.org</a>',
            },
          ],
          tag: [
            { type: "Emoji", name: ":sunset:", icon: { type: "Image", url: `${base}/emoji.png` } },
          ],
          publicKey: {
            id: `${actor(name[1])}#main-key`,
            owner: actor(name[1]),
            publicKeyPem: PUBLIC_PEM,
          },
        });
      }
      outgoing.statusCode = 404;
      outgoing.end();
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as AddressInfo;
  base = `http://127.0.0.1:${port}`;

  const post = async (from: string, activity: Record<string, unknown>) => {
    const body = JSON.stringify(activity);
    const date = new Date().toUTCString();
    const digest = `SHA-256=${createHash("sha256").update(body).digest("base64")}`;
    const signed = `(request-target): post /ap/inbox\nhost: ${appHost}\ndate: ${date}\ndigest: ${digest}`;
    const signature = sign("sha256", Buffer.from(signed), privateKey).toString("base64");
    // Not `fetch`: it sends its own Host, and the signature covers the one the app is known by.
    const target = new URL(`${apiUrl}/ap/inbox`);
    return new Promise<number>((resolve, reject) => {
      const sent = http.request(
        {
          host: target.hostname,
          port: target.port,
          path: target.pathname,
          method: "POST",
          headers: {
            host: appHost,
            date,
            digest,
            "content-type": "application/activity+json",
            "content-length": Buffer.byteLength(body),
            signature: `keyId="${actor(from)}#main-key",algorithm="rsa-sha256",headers="(request-target) host date digest",signature="${signature}"`,
          },
        },
        (response) => {
          response.resume();
          resolve(response.statusCode ?? 0);
        },
      );
      sent.on("error", reject);
      sent.end(body);
    });
  };

  return {
    host: `127.0.0.1:${port}`,
    actor,
    received,
    post,
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

/** A public post of `name`'s, its content HTML as servers send it. */
export function publicNote(fediverse: Fediverse, name: string, content: string) {
  const id = randomUUID();
  return {
    id: `${fediverse.actor(name)}/statuses/${id}`,
    type: "Note",
    attributedTo: fediverse.actor(name),
    content,
    published: new Date().toISOString(),
    url: `http://${fediverse.host}/@${name}/${id}`,
    to: ["https://www.w3.org/ns/activitystreams#Public"],
    cc: [`${fediverse.actor(name)}/followers`],
  };
}

/** The stand-in's photo as a post's attachment, described by `alt`. */
export function photo(fediverse: Fediverse, alt: string) {
  return {
    type: "Document",
    mediaType: "image/jpeg",
    url: `http://${fediverse.host}/photo.jpg`,
    name: alt,
    width: 960,
    height: 640,
  };
}

/** `type` of `object` by `name`, as an activity. */
export function activity(fediverse: Fediverse, name: string, type: string, object: unknown) {
  return {
    "@context": "https://www.w3.org/ns/activitystreams",
    id: `${fediverse.actor(name)}/activities/${randomUUID()}`,
    type,
    actor: fediverse.actor(name),
    object,
  };
}
