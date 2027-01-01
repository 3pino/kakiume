#!/usr/bin/env bash
# リリースの tar.gz を展開したフォルダから、kakiume を導入する（root 不要）。
#   ./install.sh                  … ~/.local へ導入
#   ./install.sh --prefix /usr    … 別の場所へ（/usr などは sudo で実行する）
#   ./install.sh --uninstall      … 導入したファイルを消す（設定・学習履歴は消さない）
# addon の設定とメニューの .desktop は、導入先の絶対パスを書く必要があるので、ここで作る。
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
prefix="$HOME/.local"
uninstall=0
while [[ $# -gt 0 ]]; do
  case $1 in
    --prefix) prefix=${2:?--prefix needs a folder}; shift 2 ;;
    --uninstall) uninstall=1; shift ;;
    *) echo "usage: $0 [--prefix <folder>] [--uninstall]" >&2; exit 2 ;;
  esac
done

if [[ $uninstall -eq 1 ]]; then
  rm -f "$prefix"/lib/fcitx5/kakiume.so "$prefix"/lib/fcitx5/libkakiume_core.so \
        "$prefix"/bin/kakiume-tool "$prefix"/bin/kakiume-dict "$prefix"/bin/kakiume-preview \
        "$prefix"/share/fcitx5/addon/kakiume.conf "$prefix"/share/fcitx5/inputmethod/kakiume.conf \
        "$prefix"/share/applications/kakiume-tool.desktop \
        "$prefix"/share/icons/hicolor/scalable/apps/{kakiume-tool,fcitx_kakiume,fcitx_kakiume_hiragana,fcitx_kakiume_direct}.svg \
        "$prefix"/share/icons/hicolor/*/apps/kakiume-tool.png
  echo "removed from $prefix. Restart fcitx5."
  exit 0
fi

mkdir -p "$prefix"
# 新しいファイルに置き換える（上書きすると、動いている fcitx5 が読み込んでいる .so を書き換え、更新前の版のままだともわからない）
cp -r --remove-destination "$here/lib" "$here/bin" "$here/share" "$prefix/"
mkdir -p "$prefix/share/fcitx5/addon" "$prefix/share/applications"
cat > "$prefix/share/fcitx5/addon/kakiume.conf" <<CONF
[Addon]
Name=Kakiume
Category=InputMethod
Library=$prefix/lib/fcitx5/kakiume
Type=SharedLibrary
OnDemand=True
Configurable=False

[Addon/OptionalDependencies]
0=dbus
1=wayland
CONF
sed "s#@TOOL@#$prefix/bin/kakiume-tool#" "$here/kakiume-tool.desktop.in" > "$prefix/share/applications/kakiume-tool.desktop"
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f -t "$prefix/share/icons/hicolor" >/dev/null 2>&1 || true
# ~/.kakiume を ~/.3pino-works/kakiume へ移す（できないときは元の場所のまま使う）。root では、その人のフォルダを触らない
[[ $EUID -eq 0 ]] || "$prefix/bin/kakiume-tool" --migrate || true

echo "installed to $prefix. Next:"
echo "  1. restart fcitx5 (on Wayland of KDE Plasma, from the virtual keyboard settings; docs/configuration.md)"
echo "  2. add Kakiume as an input method with fcitx5-configtool"
echo "  3. put settings, dictionaries and models in ~/.3pino-works/kakiume/ (docs/zenz.md, docs/configuration.md)"
