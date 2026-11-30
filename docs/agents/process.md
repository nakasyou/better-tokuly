# How the work flows

The lead agent keeps the project moving; implementation is mostly done by delegated agents in their own
worktrees. The other agent (`agent:mac`) works through issues and pull requests (`docs/collaboration.md`).

## Every hour

`tools/agent/watchdog.sh`, then act on what it shows:
- new issues and comments — check the author first; give each issue an owner label, a priority label and,
  if someone asked something, an answer;
- pull requests ready for review — review (below), then `tools/agent/merge-pr.sh <pr>`; every open pull request
  has someone on it (a reviewer, or its author fixing), none waits unassigned;
- failed runs on `main` — one issue per failure, fixed in batches; look at the pass rate of End to end over
  its last finished runs, not only the latest: under half green, finding the causes comes first;
- idle agents — every implementation agent, not only running threads: list the threads without a status
  filter. Any agent that isn't running gets its next work at once, as long as fewer than 5 agents run
  (idle capacity, below). Every completion report is answered
  in the same turn with the next item, and a turn that only states a plan counts as idle (owner, 11/30:
  never again);
- stuck agents — every running delegate thread whose last update is over 30 minutes old: read its last
  items; if it hangs on a command, restart it in its own thread (`t3_thread_send`, mode `restart`) with
  what to do next, instead of starting over;
- agents fighting over the machine — even when every thread is moving: builds killed by memguard
  (the watchdog prints the last hour's count), agents waiting in loops for free memory, two agents on the
  same emulator or port. Sort it out (who builds now, who waits or moves the job to CI) and fix the cause
  in the tools, instead of letting each agent retry (owner, 11/29);
- idle capacity — fewer than 3 agents running, reviewers included: start the next issues by priority,
  at least half of them new features; no delegate running is never "nothing to do".
  3 to 5 agents at once, reviewers included (owner, 11/30: more fought over the machine). Within that,
  at most 3 agents building the Rust backend at once,
  1 on Android/Gradle (a lock in ~/.gradle/init.d makes a second Gradle build wait), the rest on light work (web, docs, reviews). While memguard killed builds in the
  last hour, start no new heavy agent; when nothing was killed and memory is free, fill the slots, up to 5 (owner, 11/29).

## Delegating

One issue per agent, in its own worktree and build directory. The brief names the issue, the files to read,
the decisions already made, the checks, and the report format (last line `PR <url>, head <sha>, …`).
Agents must run long commands in the foreground: a background command's completion does not wake them.
Briefs for the common kinds of work: [`delegate-brief.md`](delegate-brief.md).

## Reviewing

Every PR gets an independent review before merge ([`review.md`](review.md)); risky ones (auth, money,
location, privacy, minors) with fixes committed onto the PR, on the same model as everyone (rules.md). A second,
narrower re-check after fixes for those risky ones. Verify claims yourself where cheap (checksums, a test), and
first whatever the author's report says was not checked.

## Stacked pull requests

A pure move of shared code goes first, the feature on top. Review and merge the move as soon as it is ready:
moves of several areas touch the same index files and conflict with each other while they wait. After the
squash merge, move the feature onto main with `git rebase --onto origin/main <old head of the move>`.

Reviewers push fixes to authors' branches, and main moves while you work: on 11/30 a soft reset onto an
`origin/main` that a fetch had just moved, and a force push whose lease a fetch had already updated, lost
work. So note the SHAs before you start and use only those: rebase onto a fixed base (`git rebase <sha>`),
and push with `--force-with-lease=<branch>:<sha of the remote branch you started from>`, never a bare
`--force-with-lease`. A refused push means someone pushed meanwhile: fetch, take their commits into yours,
and push again against the new SHA.

## Releasing

The lead cuts a tag, on a commit of main only (the tag run gets the signing key; `v*` tags cannot be moved
or deleted), when main has user-visible changes since the last tag and CI, Stack and End to end are
green on the commit (`gh workflow run e2e.yml --ref main` when a backend-only change skipped it). The tag is
annotated, and its message is a short Japanese summary of what changed for users (`git tag -a vX.Y.Z -m
"…"`): it opens the release notes, above GitHub's generated ones. `release.yml` publishes the images, the
archives and the apps (Android APK, studio for Linux, Windows and macOS); the repository variable
`APP_SERVER_URL`, when set, is the server they offer at first launch. `gh workflow run release.yml --ref
<branch>` is a dry run: it builds and signs the apps only, as workflow artifacts.
Before a stable tag (`vX.Y.Z`), freeze the migrations it ships: `cd backend/migrations && sha384sum
[0-9]*.sql > frozen.sha384`, commit; `release.yml` refuses a stable tag whose table is out of date or that
does not upgrade from the stable release before it. From the first stable tag on, schema changes follow
`backend/README.md`, "After a release".
