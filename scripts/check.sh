#!/usr/bin/env bash
# srcOS development checks.
#
#   ./scripts/check.sh              full check (fmt, tests, kernel, shell syntax)
#   ./scripts/check.sh --fast       skip the kernel build
#   ./scripts/check.sh --pin-sources   see scripts/pin-sources.sh#
# Requires: cargo/rustc. Optional: rustfmt, clippy, shellcheck, and the
# x86_64-unknown-none target for the kernel. Everything optional is reported as
# a skip, never as a failure.
set -uo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
cd "$ROOT" || exit 1

FAST=0
for arg in "$@"; do
    case "$arg" in
        --fast) FAST=1 ;;
        --pin-sources) exec "$HERE/pin-sources.sh" "${@:2}" ;;
        -h|--help) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "check: unknown argument '$arg'" >&2; exit 2 ;;
    esac
done

failed=0
step() { printf '\n==> %s\n' "$*"; }
ok() { printf '    ok\n'; }
skip() { printf '    skip: %s\n' "$*"; }
fail() { printf '    FAIL: %s\n' "$*" >&2; failed=1; }

step "rustfmt"
if cargo fmt --all -- --check >/dev/null 2>&1; then
    ok
else
    # A formatting diff is a report, not a build failure.
    cargo fmt --all -- --check 2>&1 | head -n 40
    fail "cargo fmt --check (run 'cargo fmt --all')"
fi

step "clippy"
if cargo clippy --workspace --all-targets -- -D warnings >/tmp/srcos-clippy.log 2>&1; then
    ok
else
    if grep -q "no such command" /tmp/srcos-clippy.log 2>/dev/null; then
        skip "clippy not installed"
    else
        tail -n 40 /tmp/srcos-clippy.log
        fail "clippy"
    fi
fi

step "tests (workspace)"
if cargo test --workspace --quiet; then ok; else fail "cargo test --workspace"; fi

step "tests (kernel abi)"
if cargo test --manifest-path kernel/Cargo.toml -p srcabi --quiet; then
    ok
else
    fail "cargo test -p srcabi"
fi

step "linux target check"
if rustup target list --installed 2>/dev/null | grep -qx x86_64-unknown-linux-gnu; then
    # The executor is Linux-only, so a Windows/macOS host never compiles it.
    if cargo check --workspace --target x86_64-unknown-linux-gnu --quiet; then
        ok
    else
        fail "cargo check --target x86_64-unknown-linux-gnu"
    fi
else
    skip "target x86_64-unknown-linux-gnu not installed (rustup target add x86_64-unknown-linux-gnu)"
fi

if [ "$FAST" = "0" ]; then
    step "kernel release build"
    if rustc --print target-list | grep -qx x86_64-unknown-none; then
        if (cd kernel && cargo build --release --target x86_64-unknown-none --quiet); then
            ok
        else
            fail "kernel build"
        fi
    else
        skip "target x86_64-unknown-none not installed (rustup target add x86_64-unknown-none)"
    fi
fi

step "shell syntax"
mapfile -t shells < <(
    find build integrations scripts -type f ! -name '*.md' -print0 2>/dev/null |
        xargs -0 grep -IlE '^#!.*(ba)?sh' 2>/dev/null
)
if [ "${#shells[@]}" -gt 0 ]; then
    bad=0
    for s in "${shells[@]}"; do
        if ! bash -n "$s"; then
            fail "bash -n $s"
            bad=1
        fi
    done
    [ "$bad" -eq 0 ] && ok
else
    skip "no shell scripts found"
fi

step "shellcheck"
if command -v shellcheck >/dev/null 2>&1; then
    if [ "${#shells[@]}" -gt 0 ]; then
        if shellcheck -S warning "${shells[@]}"; then ok; else fail "shellcheck"; fi
    else
        skip "no shell scripts found"
    fi
else
    skip "shellcheck not installed"
fi

step "fastfetch smoke test"
if cargo run --quiet -p fastfetch -- --no-color --art branding/ascii-art.txt >/dev/null; then
    ok
else
    fail "fastfetch"
fi

step "manifest round-trip"
if cargo run --quiet -p srcos-runtime -- apps >/dev/null; then
    ok
else
    fail "srcos-runtime apps"
fi

printf '\n'
if [ "$failed" -ne 0 ]; then
    echo "check: FAILED" >&2
    exit 1
fi
echo "check: all green"
