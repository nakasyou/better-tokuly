#!/usr/bin/env bash
# Prints an image already in the registry that was built from the same files as HEAD:
#
#   tools/ci/registry-image.sh ci-backend backend -- backend proto buf.yaml buf.lock infra/docker/backend.Dockerfile tools/ci/third-party-notices.sh docs/third-party.md LICENSE
#
# Each package is searched, in order, for a version tagged sha-<commit> whose commit lies
# between the last commit that changed the given paths and HEAD. Exits 1 when there is none.
# Needs the full history and GH_TOKEN with read access to the packages.
set -euo pipefail
: "${GITHUB_REPOSITORY:?}"
packages=()
while [ "$1" != -- ]; do packages+=("$1"); shift; done
shift
last=$(git log -1 --format=%H HEAD -- "$@" ':!*.md')
[ -n "$last" ] || exit 1
owner=${GITHUB_REPOSITORY%/*} repo=${GITHUB_REPOSITORY#*/}
kind=$(gh api "users/$owner" --jq 'if .type == "Organization" then "orgs" else "users" end')
for package in "${packages[@]}"; do
  # The newest first; per-architecture versions (sha-…-amd64) are left out.
  tags=$(gh api "$kind/$owner/packages/container/$repo%2F$package/versions?per_page=100" \
    --jq '.[].metadata.container.tags[] | select(test("^sha-[0-9a-f]{12,40}$"))' 2>/dev/null) || continue
  for tag in $tags; do
    commit=${tag#sha-}
    git merge-base --is-ancestor "$last" "$commit" 2>/dev/null || continue
    git merge-base --is-ancestor "$commit" HEAD 2>/dev/null || continue
    echo "ghcr.io/$GITHUB_REPOSITORY/$package:$tag"
    exit 0
  done
done
exit 1
