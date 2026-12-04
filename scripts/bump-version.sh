#!/usr/bin/env bash
# 使い方: scripts/bump-version.sh 0.2.0     … 版を、すべての場所で揃える（タグ v0.2.0 は、コミットしてから打つ）
#         scripts/bump-version.sh --check   … 場所ごとの版がそろっているかを確かめる（CI・リリースが使う）
#         scripts/bump-version.sh --check v0.2.0 … さらに、タグの版とも一致するかを確かめる
# kakiume は IME 本体（コア・アドオン）とツールで 1 つの版。版の置き場所:
#   core/Cargo.toml・tool/src-tauri/Cargo.toml（と、それぞれの Cargo.lock）・tool/src-tauri/tauri.conf.json・tool/package.json（と package-lock.json）
set -euo pipefail
cd "$(dirname "$0")/.."

cargo_version() { perl -ne 'if (/^version = "([^"]*)"/) { print $1; exit }' "$1"; }
versions() {
  echo "core/Cargo.toml $(cargo_version core/Cargo.toml)"
  echo "tool/src-tauri/Cargo.toml $(cargo_version tool/src-tauri/Cargo.toml)"
  echo "tool/src-tauri/tauri.conf.json $(jq -r .version tool/src-tauri/tauri.conf.json)"
  echo "tool/package.json $(jq -r .version tool/package.json)"
  echo "tool/package-lock.json $(jq -r '.version, .packages[""].version' tool/package-lock.json | sort -u | paste -sd,)"
}

if [[ ${1:-} == --check ]]; then
  all=$(versions)
  echo "$all"
  distinct=$(echo "$all" | awk '{print $2}' | sort -u)
  if [[ $(echo "$distinct" | wc -l) -ne 1 ]]; then echo "版がそろっていません（scripts/bump-version.sh <版> で揃える）" >&2; exit 1; fi
  if [[ -n ${2:-} && "v$distinct" != "$2" ]]; then echo "タグ $2 と、ファイルの版 v$distinct が一致しません" >&2; exit 1; fi
  exit 0
fi

V=${1:?版を指定してください（例: 0.2.0）}
[[ $V =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "版は 1.2.3 の形で指定してください" >&2; exit 1; }

tmp=$(mktemp)
jq --arg v "$V" '.version = $v' tool/src-tauri/tauri.conf.json > "$tmp" && mv "$tmp" tool/src-tauri/tauri.conf.json
jq --arg v "$V" '.version = $v' tool/package.json > "$tmp" && mv "$tmp" tool/package.json
jq --arg v "$V" '.version = $v | .packages[""].version = $v' tool/package-lock.json > "$tmp" && mv "$tmp" tool/package-lock.json
for f in core/Cargo.toml tool/src-tauri/Cargo.toml; do
  perl -0pi -e 's/^version = "[^"]*"/version = "'"$V"'"/m' "$f"
done
echo "版を $V にしました。Cargo.lock を更新します"
cargo update -p kakiume_core --offline --manifest-path core/Cargo.toml >/dev/null 2>&1 || cargo update -p kakiume_core --manifest-path core/Cargo.toml >/dev/null
cargo update -p kakiume-tool --offline --manifest-path tool/src-tauri/Cargo.toml >/dev/null 2>&1 || cargo update -p kakiume-tool --manifest-path tool/src-tauri/Cargo.toml >/dev/null
cargo update -p kakiume_core --offline --manifest-path tool/src-tauri/Cargo.toml >/dev/null 2>&1 || true
git diff --stat
