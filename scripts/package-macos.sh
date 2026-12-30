#!/bin/sh
# Build the native host and bundle the workers from this Cargo invocation.
set -eu
cd "$(dirname "$0")/.."
. ./env.sh
case "${1:-release}" in
  release) profile=release; set -- --release ;;
  debug) profile=debug; set -- ;;
  *) echo "usage: $0 [release|debug]" >&2; exit 2 ;;
esac
dir="$PWD/target/$profile/bundle/macos"
mkdir -p "$dir"
stage=$(mktemp -d "$dir/stage.XXXXXX")
out="$stage/Toolbox.app"
bin="$out/Contents/MacOS"
res="$out/Contents/Resources"
mkdir -p "$bin" "$res/Licenses"
cargo build --locked "$@" -p toolbox-desktop --features custom-protocol \
  --message-format=json-render-diagnostics > "$stage/artifacts.jsonl"
python3 - "$stage" <<'PY'
import json, pathlib, plistlib, shutil, sys
stage = pathlib.Path(sys.argv[1])
contents = stage / 'Toolbox.app/Contents'
binaries = {}
with (stage / 'artifacts.jsonl').open() as messages:
    for line in messages:
        msg = json.loads(line)
        if msg['reason'] == 'compiler-artifact' and msg['target']['name'] == 'toolbox-desktop' and msg['executable']:
            binaries['toolbox-desktop'] = msg['executable']
        if msg['reason'] == 'build-script-executed' and 'toolbox-desktop' in msg['package_id']:
            native = pathlib.Path(dict(msg['env'])['TOOLBOX_NATIVE_DIR'])
            for name in ('plugin-health','plugin-cache','plugin-proxygo','plugin-frameport','plugin-codex','plugin-keyshare'):
                binaries[name] = native/name
for name in ('toolbox-desktop', 'plugin-health', 'plugin-cache','plugin-proxygo','plugin-frameport','plugin-codex','plugin-keyshare'):
    shutil.copy(binaries[name], contents / 'MacOS' / name)
desktop = pathlib.Path('apps/desktop')
cfg = json.loads((desktop / 'tauri.conf.json').read_text())
info = plistlib.loads((desktop / 'Info.plist').read_bytes())
info.update(CFBundleName=cfg['productName'], CFBundleDisplayName=cfg['productName'],
    CFBundleIdentifier=cfg['identifier'], CFBundleShortVersionString=cfg['version'],
    CFBundleVersion=cfg['version'], CFBundleDevelopmentRegion='zh_CN',
    CFBundlePackageType='APPL', CFBundleExecutable='toolbox-desktop', CFBundleIconFile='icon.icns',
    LSMinimumSystemVersion='13.0',
    LSApplicationCategoryType='public.app-category.utilities', NSHighResolutionCapable=True)
(contents / 'Info.plist').write_bytes(plistlib.dumps(info))
(stage / 'artifacts.jsonl').unlink()
PY
cp apps/desktop/icons/icon.icns "$res/"
(
  cd plugins/frameport/bridge
  mod=$(go list -m -f '{{.Dir}}' github.com/knallli/alpha2go)
  cp "$mod/NOTICE" "$mod/LICENSE" "$res/Licenses/"
  for module in crypto sys; do
    lib=$(go list -m -f '{{.Dir}}' "golang.org/x/$module")
    cp "$lib/LICENSE" "$res/Licenses/go-$module.txt"
  done
  goroot=$(go env GOROOT)
  if [ ! -f "$goroot/LICENSE" ]; then goroot="$goroot/.."; fi
  cp "$goroot/LICENSE" "$res/Licenses/go.txt"
)
plutil -lint "$out/Contents/Info.plist"
sign_code() {
  if [ -n "${TOOLBOX_MACOS_IDENTITY:-}" ]; then
    codesign --force --timestamp --options runtime --sign "$TOOLBOX_MACOS_IDENTITY" "$1"
  else
    codesign --force --sign - "$1"
  fi
}
for name in plugin-proxygo plugin-frameport plugin-codex plugin-health plugin-cache plugin-keyshare; do
  sign_code "$bin/$name"
done
sign_code "$out"
codesign --verify --deep --strict "$out"
if [ -d "$dir/Toolbox.app" ]; then
  mv "$dir/Toolbox.app" "$(mktemp -d "$dir/previous.XXXXXX")/"
fi
mv "$out" "$dir/Toolbox.app"
rmdir "$stage"
echo "$dir/Toolbox.app"
