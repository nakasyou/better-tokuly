# Decisions of the product owner

Binding for every agent. Newer lines win over older ones. Dates are 2026.

## Product

- Tokuly is a rebuild of the original Tokuly: carry over **every** original feature; look and implementation
  are free (not a clone). Audience: Japanese high schoolers and Gen Z first, then everyone, engineers too.
  Inspirations: Bump/Zenly (the map is the heart), Instagram, Twitter, Misskey.
- UI copy: Japanese first, casual and friendly (「友達と位置情報共有を楽しもう!」), English second.
- Minors: privacy-protective defaults decided at sign-up and stored, never recomputed from today's date.
  The defaults are the decision on #138; an answer under 13 makes the account "too young" (no use, a way to
  delete it, no second answer) (11/27, left to the lead).
- Buying coins stays a web screen until store distribution is decided; decide before the first store
  release (Google Play / App Store billing or no purchase entry in store builds) (11/27, left to the lead).
- Third parties (mini apps, bots, federation) never get Tokuly's internal user IDs. Mini apps and bots get a
  per-app pseudonymous ID plus display name and avatar at most, no handle; minors' data is not passed to mini
  apps beyond their own per-app ID and name. Federation publishes only the `@handle@host` address the person
  opted in to publish, with a random actor ID (11/29, left to the lead).
- Tokuly Bot: other people's words reach an AI provider only with their consent, and a member's settings are
  never visible to the group (silence, with a hint shown only to that member) (11/29, left to the lead).

## Engineering

- Pre-release: breaking changes are fine; restructure for readability rather than minimise diffs.
- Style reference: the code, READMEs and docs as they were up to commit `060b8f66` (PR #67). Match their
  structure, density and tone.
- READMEs say what a thing is, how to run it and the binding rules — nothing else. Docs keep one level of
  detail, state each fact once, no history or narration (11/26).
- Web and mobile share platform-neutral logic only (`packages/`); no multi-purpose "universal" components;
  small duplication beats a shared abstraction with platform branches (11/25).
- Never wait for CI: merge after review and local checks; collect CI failures and fix them in batches;
  everything green before a release tag (11/24, 11/26). A newer push cancels older runs, main included; End to end and the iOS
  builds run on main only, iOS end to end nightly — CI must never be the bottleneck (11/27).
- Release when it can be released: once main is green (CI, Stack, End to end) and users would notice a
  change since the last tag, the lead tags it; the GitHub Release carries the apps (Android APK, studio
  bundles), not only the server images (11/29, #767).
- Pull requests that change the UI carry screenshots (phone and desktop, Japanese, test data only) (11/26).
- One outcome per issue, one concern per PR; review fixes go on the same PR (11/26).
- A machine-wide setting lives in machine config and is checked by `tools/agent/machine/env-check.sh`;
  state facts about the environment only after checking them (11/26).

- No reinventing the wheel, however thin the feature: if a maintained package or library does it, use it,
  unless it is genuinely unsuitable (very hard to use, unmaintained, too heavy, wrong licence) — say why in
  the PR. Before building anything, search first and name what was found; replace existing hand-written
  code that a library does. Within the licence allow-list and the weekly audit (`backend/deny.toml`,
  `pnpm audit`) (11/29).
- Anything a published standard defines (RFC, IEEE, W3C, WHATWG, Unicode, ISO, IANA registries…) is never
  implemented by hand: hand-written code cannot be shown correct on every edge case. Use a library that
  implements it, even if it duplicates a dependency or needs adapting; a licence problem means finding
  another one or asking the owner, not writing our own. Where truly none exists, the code runs the
  standard's official test vectors / conformance suite in CI, and the PR says so (11/29).

## Tools and money

- The CI runs on GitHub-hosted runners only (public repo: no self-hosted runners); GHCR may be used freely;
  jobs stay isolated per runner (11/26).
- No model costlier than Opus 5.5 at effort medium, for the lead, every agent and every review; no effort
  high, no Fable, no Mythos (11/30, replaces the prepaid key's "strongest model" of 11/26; the key is never
  stored in the repository).
- 3 to 5 agents at once, reviewers included; more fought over memory, disk and the emulator (11/30).
  Lower the count by not handing out the next item, never by cancelling work in flight.
- Security: fix an attack only if it works under realistic preconditions; the finding names the attacker
  (any signed-in user, a remote server, an uploader…), what they need and what they gain. Anything less is a
  note, not a fix or a follow-up issue; hardening against attacks that cannot happen is technical debt and
  may be removed (11/30).
