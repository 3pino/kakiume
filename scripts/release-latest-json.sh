#!/usr/bin/env bash
# 使い方: scripts/release-latest-json.sh <タグ> <版> <リポジトリ> <インストーラーの .sig のあるフォルダー>  → ./latest.json を作る
# Windows のインストーラー（NSIS）と Linux の .deb の署名（.sig）から、Tauri のアップデーターが読む latest.json を作る（disnans と同じ形）。
# tar.gz・zip（手で展開する版）は、アップデーターの対象ではない。
set -euo pipefail
TAG=$1; VERSION=$2; REPO=$3; DIR=$4
NSIS="kakiume_${VERSION}_x64-setup.exe"
DEB="kakiume_${VERSION}_amd64.deb"
for f in "$NSIS" "$DEB"; do
  test -s "$DIR/$f.sig" || { echo "::error::$f.sig がありません"; exit 1; }
done
base="https://github.com/$REPO/releases/download/$TAG"
jq -n --arg v "$VERSION" --arg date "$(date -u +%Y-%m-%dT%H:%M:%S.000Z)" \
  --arg ns "$base/$NSIS" --rawfile nss "$DIR/$NSIS.sig" \
  --arg deb "$base/$DEB" --rawfile debs "$DIR/$DEB.sig" \
  '{version:$v, notes:"", pub_date:$date, platforms:{
     "linux-x86_64-deb":{signature:$debs,url:$deb},
     "windows-x86_64":{signature:$nss,url:$ns},
     "windows-x86_64-nsis":{signature:$nss,url:$ns}}}' > latest.json
cat latest.json
