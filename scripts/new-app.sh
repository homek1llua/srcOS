#!/usr/bin/env bash
# Create a new .srcapp manifest from the template.
#
#   ./scripts/new-app.sh org.example.tool "Example Tool" linux usr/bin/tool
#   ./scripts/new-app.sh com.example.thing "Thing" win32 opt/com.example.thing/thing.exe
#
# The manifest is written to apps/<id>.srcapp and immediately parsed by
# `srcos-runtime plan`, so a typo fails here rather than at first launch.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
TEMPLATE=$HERE/app-template.srcapp

[ "$#" -eq 4 ] || {
    sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
}

id=$1
name=$2
personality=$3
exec=$4

case "$id" in
    *.*) ;;
    *) echo "new-app: id '$id' must contain a '.' (reverse-DNS style)" >&2; exit 2 ;;
esac

case "$personality" in
    native|linux|win32|darwin|android) ;;
    *) echo "new-app: personality must be native, linux, win32, darwin or android" >&2; exit 2 ;;
esac

dest=$ROOT/apps/$id.srcapp
if [ -e "$dest" ]; then
    echo "new-app: $dest already exists" >&2
    exit 1
fi

mkdir -p "$ROOT/apps"
sed \
    -e "s|@ID@|$id|g" \
    -e "s|@NAME@|$name|g" \
    -e "s|@PERSONALITY@|$personality|g" \
    -e "s|@EXEC@|$exec|g" \
    "$TEMPLATE" >"$dest"

echo "wrote $dest"
(cd "$ROOT" && cargo run --quiet -p srcos-runtime -- plan "apps/$id.srcapp" >/dev/null)
echo "validated: srcos-runtime plan accepts it"
