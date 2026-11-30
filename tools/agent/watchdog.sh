#!/usr/bin/env bash
# One look at everything the hourly watchdog checks; prints only what needs attention plus a summary.
#   watchdog.sh
set -uo pipefail
repo="fa0311/better-tokuly"
# The script itself, through any symlink (~/tokuly-dev/bin) and from any directory: it is re-run below.
self="$(readlink -f "${BASH_SOURCE[0]}")" || exit 1
script_dir="$(dirname "$self")"
repo_root="$(git -C "$script_dir" rev-parse --show-toplevel)" || exit 1
cd "$repo_root" || exit 1
# The hourly checks run from this checkout (~/tokuly-dev/bin links into it): a checkout left behind
# main checked the machine against old rules (#1001 sat unused for a while). Clean main follows origin.
if [ "$(git branch --show-current)" = main ] && [ -z "$(git status --porcelain)" ]; then
  before=$(git rev-parse HEAD)
  git pull -q --ff-only origin main 2>/dev/null || echo "FAIL this checkout cannot fast-forward to origin/main"
  # Rerun as the version just pulled, once.
  [ "$(git rev-parse HEAD)" != "$before" ] && [ -z "${WATCHDOG_PULLED:-}" ] && WATCHDOG_PULLED=1 exec "$self" "$@"
fi
state=${TOKULY_DEV_HOME:-$HOME/tokuly-dev}/run/watchdog.since
mkdir -p "$(dirname "$state")" || exit 1
since=$(cat "$state" 2>/dev/null || true)
if [ -z "$since" ]; then
  case "$(uname -s)" in
    Darwin) since=$(date -u -v-2H +%FT%TZ) ;;
    *) since=$(date -u -d '2 hours ago' +%FT%TZ) ;;
  esac
fi
case "$(uname -s)" in
  Linux)
    echo "== env-check"
    "$script_dir/machine/env-check.sh" | grep -E 'FAIL|disk free' || true
    ;;
  Darwin)
    echo "== macOS"
    printf 'macOS %s (%s)\n' "$(sw_vers -productVersion 2>/dev/null || echo unknown)" "$(uname -m)"
    free_gb=$(df -Pk "$HOME" | awk 'END { if (NF >= 4) printf "%d", $4 / 1024 / 1024 }')
    if [ -n "$free_gb" ]; then echo "disk free ${free_gb} GiB"; else echo "disk free unknown"; fi
    if xcode_path=$(xcode-select -p 2>/dev/null); then echo "Xcode: $xcode_path"; else echo "FAIL Xcode command-line tools are not selected"; fi
    ;;
  *)
    echo "== env-check"
    echo "skipped for unsupported operating system: $(uname -s)"
    ;;
esac
echo "== services"; tools/dev/infra.sh status 2>&1 | grep -v ' up ' || true
printf 'dev api %s\n' "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:58081/healthz)"
# The Docker VM went down unnoticed (11/30), and with it every refresh of the dev API below failed silently.
if [ "$(uname -s)" = Linux ]; then
  dev_home=${TOKULY_DEV_HOME:-$HOME/tokuly-dev}
  timeout 20 "$dev_home/vm/ssh-vm.sh" true 2>/dev/null || echo "FAIL Docker VM unreachable: VM_CPUS=4 VM_MEM=8G $dev_home/vm/start-vm.sh"
  refresh_log=$dev_home/run/dev-api-refresh.log
  # Not while a refresh still runs (one started below, by the last look), nor once a newer API is in
  # place (a build of the lead's) than the refresh that failed.
  if [ -s "$refresh_log" ] && ! tail -1 "$refresh_log" | grep -q '^dev API now runs' \
    && ! kill -0 "$(cat "$dev_home/run/dev-api-refresh.pid" 2>/dev/null)" 2>/dev/null \
    && ! [ "$dev_home/target/main/debug/tokuly" -nt "$refresh_log" ]; then
    echo "FAIL last dev API refresh did not finish: $(tail -1 "$refresh_log")"
  fi
fi
# The shared API must not be older than main's last backend change (a stale one made #430 and #474 chase ghosts).
bin=${TOKULY_DEV_HOME:-$HOME/tokuly-dev}/target/main/debug/tokuly
changed=$(git log -1 --format=%ct origin/main -- backend proto ':!*.md' 2>/dev/null || echo 0)
if [ -x "$bin" ] && [ "$(stat -c %Y "$bin")" -lt "$changed" ]; then
  # Refreshed here rather than reported: CI's build of main replaces it (logs in the run dir).
  nohup "$script_dir/machine/dev-api-from-ci.sh" >"${TOKULY_DEV_HOME:-$HOME/tokuly-dev}/run/dev-api-refresh.log" 2>&1 &
  echo $! >"${TOKULY_DEV_HOME:-$HOME/tokuly-dev}/run/dev-api-refresh.pid"
  echo "dev api older than main's backend: refreshing from CI in the background (run/dev-api-refresh.log)"
fi

# Overload: the machine hung at load 233 with swap full (11/30) before anyone looked.
if [ "$(uname -s)" = Linux ]; then
  load=$(cut -d' ' -f1 /proc/loadavg); cores=$(nproc)
  swap=$(awk '/SwapTotal/ {t=$2} /SwapFree/ {f=$2} END { if (t > 0) printf "%d", (t - f) * 100 / t; else print 0 }' /proc/meminfo)
  awk -v l="$load" -v c="$cores" 'BEGIN { exit !(l > 3 * c) }' && echo "FAIL load $load on $cores cores: find the build running too many jobs (ps -eo comm --sort=-pcpu)"
  [ "$swap" -ge 90 ] && echo "FAIL swap ${swap}% used: the machine is about to hang; stop the biggest builds now"
fi

# Builds memguard killed in the last hour: agents fighting over memory, even if every thread is moving.
memlog=${TOKULY_DEV_HOME:-$HOME/tokuly-dev}/logs/memguard.log
if [ -f "$memlog" ]; then
  kills=$(awk -v since="$(date -d '1 hour ago' '+%F %T')" '($1 " " $2) >= since && /killing (rustc|mold|ld|java)/' "$memlog" | wc -l)
  [ "$kills" -gt 0 ] && echo "FAIL memguard killed $kills builds in the last hour: agents are fighting over memory (docs/agents/process.md)"
fi

# One build directory can fill the disk while diskguard must leave it alone (in use): name it.
for t in "${TOKULY_DEV_HOME:-$HOME/tokuly-dev}"/target/*/; do
  gb=$(du -s --block-size=1G "$t" 2>/dev/null | cut -f1)
  [ "${gb:-0}" -ge 20 ] && echo "FAIL build directory $(basename "$t") is ${gb} GB: ask its agent to clean it (cargo clean -p, one directory per agent)"
done

# Agents (Linux lead only): pass the saved `t3_thread_list` JSON (no status filter) as THREADS_JSON.
# Every implementation agent in the roster that is not running is idle and needs its next item now.
roster=${TOKULY_DEV_HOME:-$HOME/tokuly-dev}/notes/agents.md
if [ -n "${THREADS_JSON:-}" ] && [ -f "$THREADS_JSON" ] && [ -f "$roster" ]; then
  echo "== agents"
  grep -E '^\| [a-z-]+ \| [0-9a-f]{8} ' "$roster" | while IFS='|' read -r _ name id queue _; do
    name=$(echo "$name" | xargs); id=$(echo "$id" | awk '{print $1}'); queue=$(echo "$queue" | xargs)
    status=$(jq -r --arg id "$id" '[.threads[]|select(.threadId|contains($id))][0]|"\(.status) \(.updatedAt[5:16])"' "$THREADS_JSON")
    case "$status" in running*) echo "ok $name running" ;; null*|"") echo "UNKNOWN $name ($id): not in the list, widen the limit" ;; *) echo "IDLE $name ($status) -> send now: $queue" ;; esac
  done
elif [ "$(uname -s)" = Linux ]; then
  echo "== agents: not checked (set THREADS_JSON to the saved t3_thread_list output)"
fi

# Pull requests: what each open one needs, judged from its last review comment against its last commit.
echo "== pull requests"
gh pr list --repo "$repo" --json number,title,isDraft,headRefName,mergeable,comments,commits --jq '
  .[] | select(.isDraft|not) |
  (.commits|last|.committedDate) as $pushed |
  ([.comments[]|select(.body|test("^## (レビュー|Mac|Review)"))]|last) as $r |
  (if $r == null then "NO REVIEW YET (is a reviewer on it?)"
   elif $r.createdAt < $pushed then "RE-REVIEW (pushed after the review)"
   elif ($r.body|test("要修正")) then "WAITING ON AUTHOR (要修正)"
   elif .mergeable == "CONFLICTING" then "CONFLICT: author rebases"
   else "READY TO MERGE (合格)" end) as $state |
  "#\(.number) \($state) \(if (.headRefName|startswith("codex/")) then "[Mac] " else "" end)\(.title[0:70])"' || echo "FAIL GitHub pull-request query failed"

# Issues: every open one carries an owner and a priority label.
echo "== issues missing labels"
gh issue list --repo "$repo" --state open --limit 300 --json number,title,labels --jq '
  .[] | ([.labels[].name]) as $l |
  select(($l|any(startswith("agent:"))|not) or ($l|any(startswith("priority:"))|not)) |
  "#\(.number) [\($l|join(","))] \(.title[0:70])"' || echo "FAIL GitHub issue query failed"

# Comments since the last run that are not our own agents' reviews or lead notes: someone may be asking.
checked_at=$(date -u +%FT%TZ)
echo "== comments since $since to read"
{ gh api --paginate "repos/$repo/issues/comments?since=$since&per_page=100" \
    --jq '.[]|"#\(.issue_url|split("/")|last) \(.body[0:140]|gsub("\n";" "))"'
  gh api --paginate "repos/$repo/pulls/comments?since=$since&per_page=100" \
    --jq '.[]|"#\(.pull_request_url|split("/")|last) [inline] \(.body[0:140]|gsub("\n";" "))"'
} 2>/dev/null | grep -vE '^#[0-9]+ (\[inline\] )?(## |Lead|補足|訂正|Review|Updated|Done|Fixed|Decision|Addressed|Owner|Scope|Duplicate|Resolved|Reopened)' || true
printf '%s\n' "$checked_at" >"$state.tmp" && mv -f "$state.tmp" "$state"

# main: only workflows whose latest finished run failed.
echo "== main CI failures"
gh run list --repo "$repo" --branch main -L 60 --json name,status,conclusion,headSha,url --jq '
  [.[]|select(.status=="completed" and .conclusion!="cancelled" and .conclusion!="skipped")] |
  group_by(.name) | map(.[0]) | .[] | select(.conclusion!="success") |
  "MAIN RED \(.name) \(.conclusion) \(.headSha[0:8]) \(.url)"' || echo "FAIL GitHub CI query failed"
