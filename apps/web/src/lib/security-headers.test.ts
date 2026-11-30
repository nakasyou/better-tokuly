import { parseDictionary, Token } from "structured-headers";
import { describe, expect, it } from "vitest";
import {
  contentSecurityPolicy,
  deploymentFrom,
  miniAppFrameOrigin,
  permissionsPolicy,
} from "./security-headers";

function directive(policy: string, name: string): string[] {
  const found = policy.split("; ").find((part) => part.startsWith(`${name} `));
  return found ? found.split(" ").slice(1) : [];
}

describe("deploymentFrom", () => {
  it("allows the origins the backend hands out", () => {
    const deployment = deploymentFrom({
      TOKULY_ENV: "production",
      TOKULY_PUBLIC_URL: "https://tokuly.example",
      TOKULY_RT_PUBLIC_WT_URL: "https://rt.tokuly.example:4433/rt",
      TOKULY_LIVEKIT_PUBLIC_URL: "wss://lk.tokuly.example",
      TOKULY_LIVE_WHIP_URL: "https://live.tokuly.example:8889",
      TOKULY_LIVE_WHEP_URL: "https://live.tokuly.example:8889",
      TOKULY_LIVE_HLS_URL: "https://live.tokuly.example:8888",
      TOKULY_LIVE_PLAYBACK_URL: "https://live.tokuly.example:9996",
      TOKULY_S3_PUBLIC_ENDPOINT: "https://s3.tokuly.example",
      TOKULY_MEDIA_URL: "https://cdn.tokuly.example/media",
    });
    expect(deployment.connect).toEqual([
      "https://rt.tokuly.example:4433",
      "wss://tokuly.example",
      "wss://lk.tokuly.example",
      "https://lk.tokuly.example",
      "https://live.tokuly.example:8889",
      "https://live.tokuly.example:8888",
      "https://live.tokuly.example:9996",
      "https://s3.tokuly.example",
    ]);
    expect(deployment.media).toEqual([
      "https://live.tokuly.example:8888",
      "https://live.tokuly.example:9996",
    ]);
    expect(deployment.files).toEqual(["https://cdn.tokuly.example"]);
  });

  it("falls back to the backend's defaults, and leaves out what is off", () => {
    const deployment = deploymentFrom({
      TOKULY_PUBLIC_URL: "https://tokuly.example",
      TOKULY_RT_PUBLIC_WT_URL: "",
      TOKULY_LIVEKIT_PUBLIC_URL: "",
    });
    expect(deployment.connect).toEqual([
      "https://tokuly.example:4433",
      "ws://tokuly.example:8082",
      "http://localhost:8889",
      "http://localhost:8888",
      "http://localhost:9996",
      "http://localhost:9000",
    ]);
  });
});

describe("deploymentFrom, the realtime gateway", () => {
  const realtime = (env: Record<string, string>) => deploymentFrom(env).connect.slice(0, 2);

  it("is reached through the edge in production", () => {
    expect(
      realtime({ TOKULY_ENV: "production", TOKULY_PUBLIC_URL: "https://tokuly.example" }),
    ).toEqual(["https://tokuly.example:4433", "wss://tokuly.example"]);
    expect(realtime({ TOKULY_ENV: "production", TOKULY_PUBLIC_URL: "http://localhost" })).toEqual([
      "https://localhost:4433",
      "ws://localhost",
    ]);
  });

  it("is reached on its own ports in development", () => {
    expect(realtime({})).toEqual(["https://localhost:4433", "ws://localhost:8082"]);
    expect(realtime({ TOKULY_RT_WS_LISTEN: "0.0.0.0:58082" })[1]).toBe("ws://localhost:58082");
  });

  it("uses the configured addresses, and none for WebTransport when it is off", () => {
    const env = {
      TOKULY_ENV: "production",
      TOKULY_PUBLIC_URL: "https://tokuly.example",
      TOKULY_RT_PUBLIC_WT_URL: "https://rt.tokuly.example/rt",
      TOKULY_RT_PUBLIC_WS_URL: " wss://rt.tokuly.example/rt/ws ",
    };
    expect(realtime(env)).toEqual(["https://rt.tokuly.example", "wss://rt.tokuly.example"]);
    expect(realtime({ ...env, TOKULY_RT_WT_LISTEN: "" })[0]).toBe("wss://rt.tokuly.example");
  });
});

describe("contentSecurityPolicy", () => {
  const deployment = {
    connect: ["https://rt.tokuly.example:4433"],
    media: [],
    files: [],
    loopbackMiniApps: false,
  };

  it("runs scripts from this origin and with the nonce only, and compiles WebAssembly", () => {
    const policy = contentSecurityPolicy(deployment, "abc");
    expect(directive(policy, "script-src")).toEqual([
      "'self'",
      "'nonce-abc'",
      "'wasm-unsafe-eval'",
    ]);
    expect(directive(policy, "object-src")).toEqual(["'none'"]);
    expect(directive(policy, "base-uri")).toEqual(["'self'"]);
    expect(directive(policy, "connect-src")).toEqual(["'self'", "https://rt.tokuly.example:4433"]);
  });

  it("lets only embeddable pages be framed", () => {
    expect(directive(contentSecurityPolicy(deployment, "n"), "frame-ancestors")).toEqual([
      "'none'",
    ]);
    expect(
      directive(contentSecurityPolicy(deployment, "n", { embeddable: true }), "frame-ancestors"),
    ).toEqual(["*"]);
  });
});

describe("miniAppFrameOrigin", () => {
  const production = { connect: [], media: [], files: [], loopbackMiniApps: false };
  const development = { ...production, loopbackMiniApps: true };
  const page = (query: string, path = "/miniapps/0193b7a2-1c2d-7e3f-8a9b-0c1d2e3f4a5b") =>
    new URL(`https://tokuly.example${path}?${query}`);

  it("allows the one origin the mini-app page names, and nothing else in a frame there", () => {
    const origin = miniAppFrameOrigin(production, page("o=https%3A%2F%2Fwarikan.example"));
    expect(origin).toBe("https://warikan.example");
    const policy = contentSecurityPolicy(production, "n", { miniApp: origin });
    // The bridge answers that frame's window: no player of a link preview may load into it.
    expect(directive(policy, "frame-src")).toEqual(["https://warikan.example"]);
    expect(directive(contentSecurityPolicy(production, "n"), "frame-src")).not.toContain(
      "https://warikan.example",
    );
  });

  it("allows nothing but a bare origin, on the mini-app page only", () => {
    for (const query of [
      "",
      "o=https%3A%2F%2Fwarikan.example%2Fapp",
      "o=https%3A%2F%2Fwarikan.example%20https%3A%2F%2Fevil.example",
      "o=*",
      "o=https%3A%2F%2F*.example",
      "o=https%3A%2F%2F*",
      "o=data%3Atext%2Fhtml%2Cx",
      "o=http%3A%2F%2Fwarikan.example",
      "o=http%3A%2F%2F127.0.0.1%3A5180",
    ])
      expect(miniAppFrameOrigin(production, page(query)), query).toBeUndefined();
    expect(
      miniAppFrameOrigin(production, page("o=https%3A%2F%2Fwarikan.example", "/chat")),
    ).toBeUndefined();
    expect(miniAppFrameOrigin(development, page("o=http%3A%2F%2F127.0.0.1%3A5180"))).toBe(
      "http://127.0.0.1:5180",
    );
    expect(
      miniAppFrameOrigin(development, page("o=http%3A%2F%2Flocalhost%3A5180")),
    ).toBeUndefined();
  });
});

describe("origins from the deployment's variables", () => {
  it("never split the policy: a host with a `;`, `,` or quote is left out", () => {
    for (const media of [
      "https://x;frame-ancestors",
      "https://x%3Bframe-ancestors",
      "https://a,b.example",
      'https://a"b.example',
      "https://a'b.example",
    ]) {
      const deployment = deploymentFrom({ TOKULY_MEDIA_URL: media });
      expect(deployment.files, media).toEqual([]);
      const policy = contentSecurityPolicy(deployment, "n");
      expect(policy.match(/frame-ancestors/g), media).toHaveLength(1);
      expect(policy, media).not.toMatch(/[,"]|'[a-z]+'b/);
    }
    expect(deploymentFrom({ TOKULY_MEDIA_URL: "https://cdn.example:8443/m" }).files).toEqual([
      "https://cdn.example:8443",
    ]);
    expect(deploymentFrom({ TOKULY_MEDIA_URL: "http://[::1]:9000/m" }).files).toEqual([
      "http://[::1]:9000",
    ]);
  });
});

describe("permissionsPolicy", () => {
  it("allows what the app uses to itself, and the players what they need", () => {
    const policy = permissionsPolicy();
    expect(policy).toContain("geolocation=(self)");
    expect(policy).toContain("camera=(self)");
    expect(policy).toContain(
      'fullscreen=(self "https://www.youtube-nocookie.com" "https://open.spotify.com")',
    );
    expect(policy).toContain("payment=()");
  });

  it("turns everything off on embeddable pages", () => {
    const policy = permissionsPolicy({ embeddable: true });
    expect(policy).toContain("geolocation=()");
    expect(policy).not.toContain("self");
  });

  it("is a Structured Fields dictionary a browser reads back as written", () => {
    const read = parseDictionary(permissionsPolicy());
    const [allowed] = read.get("fullscreen") as [[unknown, unknown][], unknown];
    expect(allowed.map(([value]) => value)).toEqual([
      new Token("self"),
      "https://www.youtube-nocookie.com",
      "https://open.spotify.com",
    ]);
    expect((read.get("payment") as [unknown[], unknown])[0]).toEqual([]);
  });
});
