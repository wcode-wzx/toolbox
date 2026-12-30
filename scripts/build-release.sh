#!/bin/bash
# Stage release files separately. Never publish a feed before its assets exist.
set -euo pipefail
cd "$(dirname "$0")/.."
. ./env.sh
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export TOOLBOX_CHANNEL_DIR="$CARGO_TARGET_DIR/release-dist/updates/v1"
dist="$CARGO_TARGET_DIR/release-dist"
case "${1:-}" in
  all) components=(proxygo frameport codex health cache toolbox) ;;
  cache+toolbox|frameport+toolbox) components=("${1%+toolbox}" toolbox) ;;
  proxygo|frameport|codex|health|cache|toolbox) components=("$1") ;;
  *) echo 'usage: build-release.sh all|cache+toolbox|frameport+toolbox|toolbox|proxygo|frameport|codex|health|cache'; exit 2 ;;
esac
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo 'Release target is macOS Apple Silicon'; exit 1; }
: "${TOOLBOX_SIGNING_KEY_PATH:?Provide an external Minisign key file}"
test -f "$TOOLBOX_SIGNING_KEY_PATH"
test ! -e "$dist" || { echo "Use a fresh staging directory. Already exists: $dist"; exit 1; }
mkdir -p "$TOOLBOX_CHANNEL_DIR"
git rev-parse HEAD > "$dist/commit"
cp updates/{stable.json,public.key} "$dist/updates/"
cp updates/v1/{stable.json,public.key} "$TOOLBOX_CHANNEL_DIR/"
cmp updates/public.key "$TOOLBOX_CHANNEL_DIR/public.key"
if [[ -n "${TOOLBOX_MACOS_IDENTITY:-}" ]]; then
  : "${TOOLBOX_NOTARY_PROFILE:?Set the notarytool Keychain profile}"
  echo '已使用 Developer ID 签名并提交 Apple 公证。' > "$dist/signing"
elif [[ "${TOOLBOX_ALLOW_ADHOC:-}" == yes ]]; then
  echo '仅提供 macOS Apple Silicon 版本。使用本地临时签名，未经 Apple 公证，首次打开可能被 macOS 安全策略拦截。请核对下载来源与 SHA-256。' > "$dist/signing"
else
  echo 'Set an Apple identity or explicitly opt into an unnotarized release.' >&2
  exit 1
fi
cargo build --release --locked -p toolbox-updater
verifier="$CARGO_TARGET_DIR/release/toolbox-updater"
for id in "${components[@]}"; do
  case "$id" in
    toolbox)
      scripts/package-macos.sh
      app="$PWD/target/release/bundle/macos/Toolbox.app"
      version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
      if [[ -n "${TOOLBOX_MACOS_IDENTITY:-}" ]]; then
        ditto -c -k --keepParent "$app" "$dist/notary.zip"
        xcrun notarytool submit "$dist/notary.zip" --keychain-profile "$TOOLBOX_NOTARY_PROFILE" --wait --output-format json > "$dist/notary.json"
        test "$(plutil -extract status raw "$dist/notary.json")" = Accepted
        xcrun stapler staple "$app"
        xcrun stapler validate "$app"
        spctl --assess --type execute "$app"
      fi
      tag="v$version"
      minimum=0.1.0
      title="Toolbox"
      notes='快捷面板独立加载，减少启动开销。配合 ClipFlow 1.1.0 支持空格展开双栏预览、调整背景透明度和记住弹窗位置。请在更新主程序后通过插件商店更新 ClipFlow。'
      ;;
    *)
      version=$(awk -F '"' '/^version = / {print $2;exit}' "plugins/$id/Cargo.toml")
      tag="$id-v$version"
      title=$(plutil -extract name raw "registry/official/$id.json")
      test "$version" = "$(plutil -extract version raw "registry/official/$id.json")"
      minimum=${TOOLBOX_MIN_HOST:-1.0.0}
      if [[ "$id" == cache || "$id" == frameport ]]; then
        minimum=$(plutil -extract minHostVersion raw "registry/official/$id.json")
      fi
      notes=$(plutil -extract description raw "registry/official/$id.json")
      if [[ "$id" == frameport ]]; then
        notes='像素蛋糕实时联动默认关闭，首次导入时可为项目命名，后续可手动追加。支持在预览中删除当前照片，受保护或被筛选隐藏的已选照片会阻止批量删除。'
      fi
      ;;
  esac
  echo "$id $tag" >> "$dist/releases"
  folder="$dist/$tag"
  mkdir "$folder"
  scripts/prepare-update.sh stable "$id" "$minimum" "$notes"
  file=$(plutil -convert json -o - "$TOOLBOX_CHANNEL_DIR/stable.json" | python3 -c 'import json,sys;print(next(a["name"] for a in json.load(sys.stdin)["feed"]["artifacts"] if a["id"]==sys.argv[1] and a["target"]=="macos-aarch64"))' "$id")
  cp "$CARGO_TARGET_DIR/update-assets/$file" "$folder/"
  "$verifier" verify stable "$TOOLBOX_CHANNEL_DIR" "$id" "$folder/$file"
  if [[ "$id" == toolbox ]]; then
    "$verifier" stable "$dist/updates" toolbox "$version" "$minimum" "$folder/$file" "$notes"
    ditto -c -k --keepParent "$app" "$folder/Toolbox-$version-macOS-arm64.zip"
    intro="首次安装请下载 **Toolbox-$version-macOS-arm64.zip**，解压后将 Toolbox.app 移入应用程序目录。需要 macOS 13 或更高版本。以 .app.tar.gz 结尾的文件供应用内更新使用。已随附 ProxyGo、Frameport、Codex 账号管家、本机体检和垃圾清理。ClipFlow 剪贴板和文本去重可在插件商店安装。"
  else
    if [[ -n "${TOOLBOX_MACOS_IDENTITY:-}" ]]; then
      ditto -c -k --keepParent "$folder/$file" "$dist/$id-notary.zip"
      xcrun notarytool submit "$dist/$id-notary.zip" --keychain-profile "$TOOLBOX_NOTARY_PROFILE" --wait --output-format json > "$dist/$id-notary.json"
      test "$(plutil -extract status raw "$dist/$id-notary.json")" = Accepted
    fi
    intro="本包由 Toolbox 更新中心自动校验和安装。需要 Toolbox $minimum 或更新版本。首次安装请下载 [Toolbox 主程序](https://github.com/wcode-wzx/toolbox/releases/latest)。"
  fi
  if [[ "$id" == frameport ]]; then
    intro="$intro

新建项目时请先回到像素蛋糕首页，随后保持目标项目的精修页打开。导入可能使像素蛋糕切到前台。相机删除无法撤销，配对的 RAW 与 JPEG 或 HEIF 会一起删除，请先备份。"
  fi
  printf '%s %s\n' "$title" "$version" > "$dist/$tag.title"
  printf '%s\n\n%s\n\n%s\n' "$notes" "$intro" "$(cat "$dist/signing")" > "$dist/$tag.md"
  (cd "$folder" && shasum -a 256 ./* > SHA256SUMS)
done
echo "$dist"
