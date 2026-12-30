#!/bin/bash
# macOS integration test. Keep every release, key, app and user profile isolated.
set -euo pipefail
cd "$(dirname "$0")/.."
. ./env.sh
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
dir=$(mktemp -d "$CARGO_TARGET_DIR/updates-test.XXXXXX")
trap 'rm -rf "$dir"' EXIT
export TOOLBOX_SIGNING_KEY_PATH="$dir/test.key"
unset TOOLBOX_RELEASE_TARGET
mkdir -p "$dir/src/"{plugins,crates}
cp -R crates/{plugin-api,native-runtime} "$dir/src/crates/"
cp -R plugins/{cache,health,frameport,proxygo,codex,keyshare} "$dir/src/plugins/"
cp Cargo.lock "$dir/src/"
echo '[workspace]
resolver = "2"
members = ["plugins/*","crates/plugin-api","crates/native-runtime"]' > "$dir/src/Cargo.toml"
sed -n '/^\[workspace.package\]/,$p' Cargo.toml >> "$dir/src/Cargo.toml"
sed -i '' 's/^version = .*/version = "1.2.0"/' "$dir"/src/plugins/*/Cargo.toml
cargo build --locked --release -p toolbox-updater
cargo build --offline --release --manifest-path "$dir/src/Cargo.toml" --target-dir "$dir/build" -p plugin-cache -p plugin-health -p plugin-proxygo -p plugin-frameport -p plugin-codex -p plugin-keyshare
sign="$CARGO_TARGET_DIR/release/toolbox-updater"
"$sign" keygen "$dir/public.key"
for id in cache health frameport proxygo codex keyshare; do
    cp "$dir/build/release/plugin-$id" "$dir/"
    "$sign" stable "$dir" "$id" 1.2.0 1.0.0 "$dir/plugin-$id" "隔离升级测试"
done
"$sign" beta "$dir" health 1.2.0 1.0.0 "$dir/plugin-cache" "错误身份"
cp "$dir/plugin-cache" "$dir/broken"
"$sign" beta "$dir" cache 1.2.0 1.0.0 "$dir/broken" "损坏文件"
printf x >> "$dir/broken"
cargo build --locked --release -p toolbox-desktop --example smoke --features custom-protocol
cargo build --locked --release -p plugin-health -p plugin-cache -p plugin-proxygo -p plugin-frameport -p plugin-codex -p plugin-keyshare --bins
for version in 1.0.0 1.2.0; do
    bundle="$dir/Toolbox.app"
    if [[ "$version" == 1.2.0 ]]; then bundle="$dir/new/Toolbox.app"; fi
    mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
    echo "$version" > "$bundle/Contents/Resources/version"
    cp "$CARGO_TARGET_DIR/release/examples/smoke" "$bundle/Contents/MacOS/toolbox-desktop"
    cp "$CARGO_TARGET_DIR/release/"plugin-{cache,health,frameport,proxygo,codex,keyshare} "$bundle/Contents/MacOS/"
    printf '<plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>%s</string><key>CFBundleExecutable</key><string>toolbox-desktop</string><key>CFBundleIdentifier</key><string>app.toolbox.desktop.smoke</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>' "$version" > "$bundle/Contents/Info.plist"
    codesign --force --deep --sign - "$bundle"
    codesign --verify --strict --deep "$bundle"
done
COPYFILE_DISABLE=1 tar -czf "$dir/previous.app.tar.gz" -C "$dir" Toolbox.app
"$sign" stable "$dir" toolbox 1.0.0 1.0.0 "$dir/previous.app.tar.gz" "测试原版"
COPYFILE_DISABLE=1 tar -czf "$dir/Toolbox.app.tar.gz" -C "$dir/new" Toolbox.app
"$sign" stable "$dir" toolbox 1.2.0 1.0.0 "$dir/Toolbox.app.tar.gz" "测试应用替换"
unset TOOLBOX_SIGNING_KEY_PATH
export TOOLBOX_TEST_UPDATES="$dir"
# Existing preferences and profiles from the in-process implementation.
prefs="$dir/test-profile/Library/Application Support"
mkdir -p "$prefs/proxygo" "$prefs/app.toolbox.desktop.smoke"
echo '{"version":1,"hosts":[]}' > "$prefs/proxygo/config.json"
echo '{"proxygo":{"startup":false,"enabled":true}}' > "$prefs/app.toolbox.desktop.smoke/plugins.json"
cp "$prefs/proxygo/config.json" "$dir/original-profile"
cp "$prefs/app.toolbox.desktop.smoke/plugins.json" "$dir/original-prefs"
for phase in install rollback recover; do
    TOOLBOX_TEST_PHASE="$phase" "$dir/Toolbox.app/Contents/MacOS/toolbox-desktop"
    codesign --verify --strict --deep "$dir/Toolbox.app"
    test -f "$prefs/app.toolbox.desktop.smoke/plugins.before-native-v1.json"
    cmp "$prefs/proxygo/config.json" "$dir/original-profile"
    cmp "$prefs/app.toolbox.desktop.smoke/plugins.json" "$dir/original-prefs"
    if [[ "$phase" == install ]]; then
        test "$(cat "$dir/Toolbox.app/Contents/Resources/version")" = 1.2.0
    else
        test "$(cat "$dir/Toolbox.app/Contents/Resources/version")" = 1.0.0
    fi
    if [[ "$phase" == rollback ]]; then
        # Corrupt the active worker only inside this disposable profile.
        for worker in "$dir/test-profile/Library/Application Support/app.toolbox.desktop.smoke/native-plugins/health/versions/"*/plugin-health; do
            printf x >> "$worker"
        done
    fi
done
echo "Toolbox.app replacement, rollback and recovery verified"
