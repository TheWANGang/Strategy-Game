#!/usr/bin/env bash
# Keeps the published viewer builds in the gh-pages branch, one folder a branch.
#   pages-store.sh update <slug> <branch> <commit line> <dist dir>
#   pages-store.sh remove <slug>
# gh-pages is kept as a single commit, rewritten each time, so old builds do not
# pile up in the repository. Runs that race each other retry from the latest.
set -euo pipefail

action=$1
slug=$2
front=${FRONT_BRANCH:-explore/worldgen}
store=${STORE:-gh-pages}
if [ "$action" = update ]; then
  branch=$3
  commit=$4
  dist=$(cd "$5" && pwd)
fi
case "$slug" in "" | . | .. | */* | .*) echo "bad folder name: $slug" >&2; exit 1 ;; esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

html_escape() { sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g; s/"/\&quot;/g'; }

for attempt in 1 2 3 4 5 6; do
  rm -rf "$work/site"
  # A token-authenticated header is already set by actions/checkout for this remote.
  if git ls-remote --exit-code --heads origin "$store" >/dev/null; then
    git fetch -q --depth 1 origin "$store"
    lease=$(git rev-parse FETCH_HEAD)
    git worktree add -q --detach "$work/site" "$lease"
  else
    lease=""
    git worktree add -q --detach "$work/site" HEAD
    git -C "$work/site" rm -rqf --ignore-unmatch .
    git -C "$work/site" clean -fdxq
  fi
  site="$work/site"

  if [ "$action" = update ]; then
    rm -rf "${site:?}/$slug"
    mkdir -p "$site/$slug"
    cp -r "$dist/." "$site/$slug/"
    printf '%s\n%s\n%s\n' "$branch" "$commit" "$(date -u +%Y-%m-%dT%H:%MZ)" > "$site/$slug/.build"
  else
    rm -rf "${site:?}/$slug"
  fi

  # The list of builds, newest first.
  links=""
  for d in $(cd "$site" && ls -1d */ 2>/dev/null | sed 's#/$##'); do
    [ -f "$site/$d/.build" ] || continue
    { read -r b; read -r c; read -r t; } < "$site/$d/.build"
    links="$t	<li><a href=\"./$d/\">$(printf %s "$b" | html_escape)</a> <small>$(printf %s "$c" | html_escape) · $t</small></li>
$links"
  done
  links=$(printf %s "$links" | sort -r | cut -f2-)
  cat > "$site/builds.html" <<EOF
<!doctype html><meta charset="utf-8"><title>Viewer builds</title>
<body style="font-family:sans-serif;max-width:46em;margin:2em auto">
<h1>Viewer builds</h1><ul>
$links
</ul></body>
EOF
  # The front page sends visitors to the main branch's build (or the list).
  front_slug="${front//\//-}"
  target="./$front_slug/"
  [ -d "$site/$front_slug" ] || target="./builds.html"
  cat > "$site/index.html" <<EOF
<!doctype html><meta charset="utf-8"><title>World viewer</title>
<script>location.replace("$target" + location.search + location.hash)</script>
<a href="$target">World viewer</a>
EOF
  touch "$site/.nojekyll"

  git -C "$site" add -A
  tree=$(git -C "$site" write-tree)
  new=$(git -C "$site" commit-tree "$tree" -m "Viewer builds")
  git worktree remove --force "$site"
  if git push -q --force-with-lease="refs/heads/$store:$lease" origin "$new:refs/heads/$store"; then
    echo "published $slug to $store"
    exit 0
  fi
  echo "gh-pages moved meanwhile; retrying ($attempt)" >&2
  sleep $((attempt * 3))
done
echo "could not update $store" >&2
exit 1
