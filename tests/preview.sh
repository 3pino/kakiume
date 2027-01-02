#!/bin/sh
# kakiume-preview: the picture and the values follow the theme of the folder THREEPINO_WORKS_HOME names.
# usage: preview.sh <kakiume-preview> <folder for candidates-preview.png>
set -eu
preview=$1
keep=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export THREEPINO_WORKS_HOME="$work"

"$preview" --values -o "$work/plain.png" > "$work/plain.txt"
grep -q '^themes in use: none' "$work/plain.txt"

mkdir -p "$work/shared/themes"
# The background's function is misspelled: that value cannot be read.
echo ':root[data-app=kakiume] { --accent: #8a2be2; --bg: lihgt-dark(#fff, #000); }' > "$work/shared/themes/test.css"
echo '{"themes":["test"]}' > "$work/shared/settings.jsonc"
"$preview" --values -o "$work/themed.png" > "$work/themed.txt"
cat "$work/themed.txt"
grep -q '^themes in use, in the order they apply:$' "$work/themed.txt"
grep -q '^  test (on for: all apps): changes the candidate window and the Kakiume tool$' "$work/themed.txt"
grep -q '^mode name, selection bar *#8a2be2 theme *#8a2be2 theme *--accent$' "$work/themed.txt"
grep -q '^window background *#fff1f2 unreadable *#1f1617 default ' "$work/themed.txt"
if cmp -s "$work/plain.png" "$work/themed.png"; then
    echo "the theme does not change the picture" >&2
    exit 1
fi
"$preview" --dark -o "$work/dark.png"
test -s "$work/dark.png"

# Both colour schemes in one run
"$preview" -o "$work/both.png" --dark-out "$work/both-dark.png"
cmp "$work/both.png" "$work/themed.png"
cmp "$work/both-dark.png" "$work/dark.png"
cp "$work/themed.png" "$keep/candidates-preview.png"
cp "$work/dark.png" "$keep/candidates-preview-dark.png"
