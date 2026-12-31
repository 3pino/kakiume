#!/usr/bin/env bash
# .deb に入れる IME 本体のファイルを build/deb/usr に集める（tauri.conf.json の bundle.linux.deb.files が取り込む）。
# 先に fcitx5 のアドオンを、prefix /usr で configure・ビルドしておく:
#   cmake -S adapters/fcitx5 -B build/fcitx5 -DCMAKE_INSTALL_PREFIX=/usr && cmake --build build/fcitx5
# ツール本体（/usr/bin/kakiume-tool）・PNG のアイコン・.desktop は Tauri の .deb が作るので、ここでは置かない。
set -euo pipefail
cd "$(dirname "$0")/.."
stage="$PWD/build/deb"
if [ -d "$stage" ]; then find "$stage" -mindepth 1 -delete; fi
mkdir -p "$stage"
DESTDIR="$stage" cmake --install build/fcitx5
usr="$stage/usr"
# Debian・Ubuntu の fcitx5 は、アドオンを /usr/lib/<multiarch>/fcitx5 から探す
multiarch=$(dpkg-architecture -qDEB_HOST_MULTIARCH)
mkdir -p "$usr/lib/$multiarch"
mv "$usr/lib/fcitx5" "$usr/lib/$multiarch/fcitx5"
rm -f "$usr/bin/kakiume-tool" "$usr/share/applications/kakiume-tool.desktop" "$usr"/share/icons/hicolor/*/apps/kakiume-tool.png
# アドオンの設定は、fcitx5 のアドオンのフォルダから探させる（導入先の絶対パスは書かない）
printf '[Addon]\nName=Kakiume\nCategory=InputMethod\nLibrary=kakiume\nType=SharedLibrary\nOnDemand=True\nConfigurable=False\n\n[Addon/OptionalDependencies]\n0=dbus\n1=wayland\n' \
  > "$usr/share/fcitx5/addon/kakiume.conf"
find "$usr" -mindepth 1 -type d -empty -delete
find "$stage" -type f | sort | sed "s#^$stage##"
