#!/bin/sh
# Clones sykk/ircx-tests, where ircx's integration and UI tests and its working
# notes (AGENTS.md, CLAUDE.md, ircclient.md, readability/, the run-ircx skill)
# live, and links it to this checkout. The repository is private, so the clone
# needs GitHub credentials (`gh auth setup-git`):
#
#   scripts/checkout-tests.sh [dir]     # default ../ircx-tests
#
# For development only: ircx never needs it to build, check or release. It
# takes the ircx-tests branch named like this one when there is one, else `main`.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
dir=${1:-$here/../ircx-tests}
url=https://github.com/sykk/ircx-tests
branch=${GITHUB_HEAD_REF:-${GITHUB_REF_NAME:-$(git -C "$here" branch --show-current)}}
if [ -n "$branch" ] && git ls-remote --exit-code --heads "$url" "$branch" > /dev/null 2>&1; then
	ref=$branch
else
	ref=main
fi
if [ -d "$dir/.git" ]; then
	git -C "$dir" fetch --depth 1 origin "$ref" && git -C "$dir" checkout -q FETCH_HEAD
else
	git clone --depth 1 --branch "$ref" "$url" "$dir"
fi
"$dir/scripts/link.sh" "$here"
echo "ircx-tests at $ref in $dir"
