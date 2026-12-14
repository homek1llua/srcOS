#!/usr/bin/env bash
# Fill in missing sha256 pins in build/packages/*.txt.
#
#   ./scripts/pin-sources.sh            download and pin unpinned sources
#   ./scripts/pin-sources.sh --check    verify that every source is pinned
#
# Run this on a networked Linux host when cutting a release, then commit the
# result. Pinning is per-package-file: only lines whose sha256 field is "-" are
# touched, and the source URL and build kind are never rewritten.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
PKG=$ROOT/build/packages
DL=${SRCOS_DL:-$ROOT/build/out/dl}
MODE=${1:-pin}

case "$MODE" in
    --check|check) verify_only=1 ;;
    --pin|pin|"") verify_only=0 ;;
    -h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "pin-sources: unknown argument '$MODE'" >&2; exit 2 ;;
esac

command -v sha256sum >/dev/null 2>&1 || {
    echo "pin-sources: sha256sum is required" >&2
    exit 1
}

mkdir -p "$DL"
missing=0
pinned=0

while IFS= read -r file; do
    tmp=$(mktemp)
    changed=0
    while IFS= read -r line; do
        # Keep comments and blank lines verbatim.
        case "$line" in
            ""|\#*) printf '%s\n' "$line" >>"$tmp"; continue ;;
            @include*) printf '%s\n' "$line" >>"$tmp"; continue ;;
        esac

        IFS='|' read -r name version source sha kind <<<"$line"
        if [ -z "${kind:-}" ]; then
            printf '%s\n' "$line" >>"$tmp"
            continue
        fi

        case "$source" in
            http://*|https://*) ;;
            *) printf '%s\n' "$line" >>"$tmp"; continue ;;
        esac

        if [ "$sha" = "-" ] || [ -z "$sha" ]; then
            if [ "$verify_only" = "1" ]; then
                echo "unpinned: $name $version" >&2
                missing=$((missing + 1))
                printf '%s\n' "$line" >>"$tmp"
                continue
            fi
            archive=$DL/$(basename "${source%%\?*}")
            if [ ! -f "$archive" ]; then
                echo "  fetch $name $version"
                curl -fL --retry 3 --connect-timeout 20 -o "$archive.part" "$source"
                mv "$archive.part" "$archive"
            fi
            actual=$(sha256sum "$archive" | cut -d' ' -f1)
            printf '  pin   %s %s -> %s\n' "$name" "$version" "$actual"
            printf '%s|%s|%s|%s|%s\n' "$name" "$version" "$source" "$actual" "$kind" >>"$tmp"
            changed=1
        else
            pinned=$((pinned + 1))
            printf '%s\n' "$line" >>"$tmp"
        fi
    done <"$file"

    if [ "$changed" = "1" ]; then
        mv "$tmp" "$file"
    else
        rm -f "$tmp"
    fi
done < <(find "$PKG" -maxdepth 1 -name '*.txt' | sort)

if [ "$verify_only" = "1" ]; then
    if [ "$missing" -ne 0 ]; then
        echo "pin-sources: $missing source(s) unpinned ($pinned pinned)" >&2
        exit 1
    fi
    echo "pin-sources: all $pinned sources are pinned"
else
    echo "pin-sources: done ($pinned already pinned)"
fi
