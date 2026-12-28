#!/usr/bin/env bash
# Run from an isolated checkout of main. A dry run never calls GitHub or edits the index.
set -euo pipefail
cd "$(dirname "$0")/.."
source ./env.sh
repo=wcode-wzx/toolbox
id=${1:-}
version=${2:-}
mode=${3:---check}
if ! [[ "$id" =~ ^[a-z][a-z0-9-]{0,63}$ && "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$mode" =~ ^--(check|publish)$ ]]; then
  echo "usage: $0 <id> <version> [--check|--publish]" >&2
  exit 2
fi
tag="$id-v$version"
out="target/plugin-dist/$tag"
manifest="$out/$id.json"
registry() { cargo run --release --locked -p plugin-store --example registry -- "$@"; }
verify() { cargo run --release --locked -p plugin-store --example verify_package -- "$1"; }

npm --prefix sdk ci --ignore-scripts --no-audit --no-fund
npm --prefix sdk test
npm --prefix sdk run pack:plugin -- "$id" "$version"
registry --check
if [[ "$mode" == --check ]] && cmp -s "$manifest" "registry/official/$id.json"; then
  cp registry/registry.json "$out/registry.json"
else
  registry --candidate "$manifest"
fi
verify "$manifest"
if [[ "$mode" == --check ]]; then exit 0; fi

# No implicit ref, force push, overwriting a Release, or publishing unrelated dirty files.
sha=$(git rev-parse HEAD)
check_tip() {
  [[ -z "$(git status --porcelain)" ]] || { echo "请在干净的工作区发布" >&2; exit 1; }
  [[ "$(gh api "repos/$repo/commits/main" --jq .sha)" == "$sha" ]] || { echo "main 已变化，请重新构建" >&2; exit 1; }
}
check_tip
assets=("$manifest")
while read -r name; do assets+=("$out/$name"); done < <(jq -r '.release.assets[].name' "$manifest")
if ! gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
  gh release create "$tag" --repo "$repo" --target "$sha" --latest=false \
    --title "$(jq -r .name "$manifest") v$version" --notes-file "plugins/$id/CHANGELOG.md" "${assets[@]}"
fi
# A retry may reuse an existing release only if all bytes are identical.
download=$(mktemp -d "$out/download.XXXXXX")
gh release download "$tag" --repo "$repo" --dir "$download"
for asset in "${assets[@]}"; do cmp "$asset" "$download/${asset##*/}"; done
verify "$download/$id.json"
check_tip
cp "$manifest" "registry/official/$id.json"
cp "$out/registry.json" registry/registry.json
registry --check
git add -- "registry/official/$id.json" registry/registry.json
git commit -m "release($id): index $tag" -- "registry/official/$id.json" registry/registry.json
git push origin HEAD:main
gh api --hostname github.com -H 'Accept: application/vnd.github.raw+json' \
  "repos/$repo/contents/registry/registry.json?ref=main" | cmp registry/registry.json -
