#!/usr/bin/env bash
# 使い方: scripts/release-latest-json.sh <タグ> <版> <リポジトリ> <インストーラーの .sig のあるフォルダー>  → ./latest.json を作る
# Windows のインストーラー（NSIS）の署名（.sig）から、Tauri のアップデーターが読む latest.json を作る。
# Linux の .deb は、アプリからは入れ替えない（リリースのページを開く）ので、ここには載せない。
set -euo pipefail
TAG=$1; VERSION=$2; REPO=$3; DIR=$4
NSIS="kakiume_${VERSION}_x64-setup.exe"
test -s "$DIR/$NSIS.sig" || { echo "::error::$NSIS.sig がありません"; exit 1; }
base="https://github.com/$REPO/releases/download/$TAG"
jq -n --arg v "$VERSION" --arg date "$(date -u +%Y-%m-%dT%H:%M:%S.000Z)" \
  --arg url "$base/$NSIS" --rawfile sig "$DIR/$NSIS.sig" \
  '{version:$v, notes:"", pub_date:$date, platforms:{
     "windows-x86_64":{signature:$sig,url:$url},
     "windows-x86_64-nsis":{signature:$sig,url:$url}}}' > latest.json
cat latest.json
