# What every delegated agent is told

Put this, plus the issue and the decisions already made, in the brief. Keep the brief itself short.
Copy the first rule into the brief word for word: a link to it is not enough, agents forget it.

- **Foreground only, never end your turn before the report**: never `run_in_background`; nothing wakes
  you after your turn ends. Split anything longer than ten minutes into calls of at most 600000 ms; to
  wait for something already running, loop in the foreground (`timeout 590 sh -c 'while pgrep -f gradle
  >/dev/null; do sleep 30; done'`, repeated).

- **Read first**: `CLAUDE.md`, the README of the area, `docs/collaboration.md`, the docs of the domain
  (`docs/events/<domain>.md`), and for backend work `docs/agents/backend-checklist.md` (binding).
- **Style**: match the code, READMEs and docs as of commit `060b8f66`. READMEs and docs don't grow;
  new detail goes into `docs/` at the same density.
- **Never end your turn with only a plan**: when told what to do next, start it in the same turn and keep
  going item after item; a reply that only says what you will do leaves you idle until someone notices.
- **Never end your turn while waiting**: a build, test or CI run you are waiting on wakes nobody when
  it finishes. Wait inside a command (`timeout 590 sh -c 'while kill -0 $PID; do sleep 15; done'`,
  repeated) or report what is left, with the run id; "I'll continue when it finishes" stalls the work.
- **Stop only your own processes**: kill by the PID you started (or your own port), never `pkill -f` by a
  command pattern — other agents run the same servers and builds from their worktrees.
- **Your own checkout**: a worktree and a build directory `$TOKULY_DEV_HOME/target/<name>`;
  `CARGO_INCREMENTAL=0`; build and test only the crates you touch plus `tokuly-server`; delete
  `debug/incremental` and the directory when done. Never `cargo clean` anything else. A big compilation
  waits for free memory in the gate by itself (`rustc-gate: … waits for memory`): no wait loops of your own.
- **Keep the existing rules** of the area you extend: audiences and blocks both ways, withdrawal events,
  rate limits, the egress guard, session revocation, account safety on mobile (`apps/mobile/README.md`).
  Classify every new RPC in `backend/crates/core/src/api_access.rs` and the dev scope catalogue.
- **Migrations**: never edit a migration file that is on main — released databases and every dev database
  have it applied, and sqlx refuses a changed checksum. Append a new file in the domain's band
  (`backend/README.md`, "After a release").
- **Web and mobile in the same PR** as the backend change they need; Japanese first.
- **Checks**: build without warnings, the touched crates' tests, `buf lint`, web/mobile lint, typecheck and
  tests, the browser or Maestro tests of the flows you changed (local emulator: `tools/agent/android.sh`; it is shared, so every APK install and Maestro run goes through
  `tools/agent/android.sh use <command…>`; never change the system locale).
  Do not wait for GitHub Actions.
- **PR**: Draft with `agent:*` and area labels, `Fixes #n`; screenshots if the UI changed
  (`gh pr create --attach`, later `tools/agent/pr-images.sh`); when local checks pass, `gh pr ready` and `needs-review`.
- **No reinventing the wheel**, however thin: before writing code, search crates.io / npm for a maintained
  library that does it and use it; hand-written code only when none exists or it is genuinely unsuitable (very
  hard to use, unmaintained, too heavy, wrong licence) — name the search and the reason in the PR.
  A published standard (RFC, IEEE, W3C, WHATWG, Unicode, ISO, IANA) is never implemented by hand.
  Licences must pass `backend/deny.toml`.
- **Fixing a bug**: look for the same pattern elsewhere and fix it there too, or list where. A client state
  built from a fetched snapshot plus realtime pushes follows `docs/realtime-consistency.md` (once it exists);
  extend the contract rather than patching one race. A flaky test is first suspected to be an app bug.
- **Tests against what CI runs**: a changed browser test also passes against a production build like CI's.
- **Report** (your last message, the lead reads only this): what changed, what you checked, what is not done
  and why; last line `PR <url>, head <sha>, checks and reviews <state>`.
