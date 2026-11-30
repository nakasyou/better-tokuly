# Request validation

A rule about one request field — a length, a range, a format, a list size, a required value — is written
once, as a [protovalidate](https://protovalidate.com) annotation in the `.proto`. The server enforces it from
generated code before the handler runs, the clients read the same rule for their forms, and the API
reference shows it. Handler code keeps only what needs state. `notify` works this way (#737); the other
domains follow in #738–#742.

```proto
import "buf/validate/validate.proto";
import "tokuly/common/v1/options.proto";

message RegisterDeviceRequest {
  string device_name = 6 [
    (buf.validate.field).string.max_len = 100,
    (tokuly.common.v1.reason) = "DEVICE_NAME_TOO_LONG"
  ];
}
```

## What goes where

In the proto, as standard rules:

| `ensure!` today | annotation |
|---|---|
| `s.chars().count() <= N`, `!s.is_empty()` | `string.max_len` / `min_len` (both count code points) |
| `(a..=b).contains(&n)` | `int32.gte` / `lte` (and the other number types) |
| `list.len() <= N`, `!list.is_empty()`, no duplicates | `repeated.max_items` / `min_items` / `unique` |
| `kind.as_known().is_some()` | `enum.defined_only` (with `not_in: [0]` when `UNSPECIFIED` is not allowed) |
| `parse_id(id)?` | `string.uuid`; an ID that may also be a `short_id` gets a predefined rule in `common` |
| no control characters, `#rrggbb`, handle shape | `string.pattern` (RE2) |
| an e-mail address, an `http(s)` URL | `string.email`, `string.uri` |
| two fields of one message (`end >= start`, `back != front`) | message-level `cel` |

Empty meaning "none" or "default" takes `ignore: IGNORE_IF_ZERO_VALUE`. In code:

- anything that reads the database, the caller or another account (`precondition`, `not_found`, `denied`,
  `already_exists`, "not yourself"), the clock ("in the future", "within two years"), or a setting
  (`CONSOLE_EDITABLE` limits: the proto may carry the hard ceiling);
- lengths people count in graphemes after `text::clean`: the proto carries the byte ceiling
  (`string.max_bytes`, `N × 40`), the code keeps the count;
- the egress policy on URLs, and start-up checks of the configuration.

Count on 2026-11-29: 1,486 `ensure!` outside tests. 242 check the configuration at start-up, 637 are
state and authorization, 607 are `invalid`. Of those, about 275 are plain field rules and enum checks,
63 grapheme or cleaned lengths, 9 settings, and of the other 260 roughly a third are same-message
comparisons, patterns and fixed sets. About 350 move to the proto.

## Server

- **Generated validators.** [`protovalidate-buffa`](https://github.com/mathematic-inc/protovalidate-buffa)
  (Apache-2.0 OR MIT) is protovalidate for buffa messages, owned and views; the other Rust ports
  (`prost-protovalidate`, `protify`) need prost. Its plugin compiles every rule, CEL included, to Rust:
  no interpreter at run time, 2872/2872 conformance cases. The build script of each package crate
  (`backend/crates/proto/codegen`) runs the plugin's `scan` and `emit` on the descriptor set it already
  builds (no extra binary) and includes the package's `.validate.rs`. Its buffa and connectrpc versions
  must match ours: pin it exactly and bump it with buffa.
  Every message of a package gets a validator: a request of another package may hold any of them, and
  its validator calls theirs (#982).
- **Enforced on entry.** `#[protovalidate_buffa::connect_impl]` on a service impl validates the request
  view before the handler runs, without an owned copy. A `tokuly-proto` test fails when a service of a
  package with rules lacks it.
- **The caller first.** Every RPC's row in `tokuly_core::api_access` says whether only a signed-in caller
  may call it (`SignedIn`) or anyone (`Anyone`). `RequestChecks` answers a caller of a `SignedIn` RPC
  without an account with `SIGN_IN_REQUIRED`, and one with a token that is no longer valid with that
  token's reason, before any rule is checked. The handlers check the caller again themselves.
- **Rules stay cheap.** protovalidate checks every rule of a request, not only until the first one fails,
  so a `max_items` does not stop a CEL rule from walking all of an overlong list. Every comprehension
  over a list or map field sits under a guard on that same field that CEL stops at
  (`this.columns.size() > 12 || this.columns.all(…)`), no larger than the field's `max_items`;
  uniqueness is `repeated.unique` (linear). `tokuly-proto`'s `cel_bounds` test parses every rule with
  the `cel` crate and fails on any other walk.
- **Reasons.** Every annotated field names its reason in `(tokuly.common.v1.reason)`; a rule with a reason
  of its own adds a `rule_reasons` entry (`{rule: "repeated.max_items", reason: "TOO_MANY_IDS"}`), and a
  CEL rule's `id` is its reason (`QUIET_HOURS_INVALID`). `tokuly_core::validation::RequestChecks`, an
  interceptor on the Connect service, turns the library's `INVALID_ARGUMENT` into our error: the first
  violation's reason in `x-tokuly-error`, its field and rule in the message, the
  `buf.validate.Violations` detail kept. A `tokuly-proto` test fails on an annotated field without a
  reason, `packages/i18n/src/reasons.test.ts` on a reason without texts.

## Clients

- `packages/api/buf.gen.yaml` sets `include_imports`, which generates `buf/validate/validate_pb.ts`
  (12 kB gzip, in the chunk of the first package with rules).
- Limits on inputs (`maxLength`, counters, steppers) are read from the schema: `rulesOf`, `maxLength` and
  `clip` in `@tokuly/api` (protobuf-es `getOption`), instead of the ~200 numbers written into web and
  mobile components today.
- Checking before sending: `requestRules()` in `@tokuly/api` loads
  [`@bufbuild/protovalidate`](https://github.com/bufbuild/protovalidate-es) (Apache-2.0) and answers
  `refusal(schema, message)`: the reason the server would refuse it with, found the same way, so the
  form shows that `errors` text. It carries a CEL and an RE2 engine (68 kB gzip in the web build), so it
  is loaded with `import()` by the forms that use it (`useRequestRules` in each app; the web loads it
  through `loadModule`), never in the entry bundle. Its Standard Schema adapter plugs into TanStack Form
  (#732).

## API reference

`backend/crates/dev/src/reference.rs` turns the rules into the JSON Schemas it already serves
(`maxLength`, `minimum`, `maxItems`, `uniqueItems`, `pattern`, `format`), and adds the rules themselves
(`x-rules`, message-level CEL rules on the message) and the reasons (`x-reasons`).

## Buf and builds

- `buf.yaml` depends on `buf.build/bufbuild/protovalidate`, pinned in `buf.lock`; the first `buf build` on a
  machine fetches it into buf's cache. Docker builds and CI path filters take `buf.lock` with `buf.yaml`.
- `buf lint` checks the annotations themselves (a `max_len` below its `min_len` fails). `buf breaking`
  (`WIRE_JSON`) ignores them: a tightened rule rejects what older clients send, so say so in the PR.
- Build cost of the API crate (`cargo build -p tokuly-proto --all-features`, the crate rebuilt with its
  build script, on a GitHub-hosted runner, mean of two runs): validators for every message an RPC takes
  cost +31 % CPU in the pilot (298 → 392 s). The plugin writes an owned and a view impl for every message
  it is given, rules or not, so with every domain's rules (#742) validators only below rules cut the
  validators from 130k to 36k generated lines, CPU time 332 → 306 s (−8 %), wall 4:26 → 3:42, peak memory
  14.9 → 14.5 GiB. Since #982 every package is a crate of its own, which gives every message a validator
  again (above) but compiles each package apart: the largest (`notes`) peaks at 2 GB, and a change to a
  package recompiles only it and the packages importing it.
