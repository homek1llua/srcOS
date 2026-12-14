# srcOS development checks (Windows host).
#
#   .\scripts\check.ps1            tests, kernel, fastfetch, install smoke test
#   .\scripts\check.ps1 -Fast      skip the kernel build
#
# The Linux-only phases (shellcheck, build.sh) are not run here; use check.sh on
# a srcOS/Linux host. Everything below works with the stable Rust toolchain and
# the x86_64-unknown-none target.

param(
    [switch]$Fast
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root

$script:failed = 0

function Step([string]$name) { Write-Host "`n==> $name" }
function Ok  { Write-Host "    ok" }
function Skip([string]$why) { Write-Host "    skip: $why" }
function Fail([string]$why) { Write-Host "    FAIL: $why" -ForegroundColor Red; $script:failed = 1 }

function Invoke-Checked([string]$label, [scriptblock]$block) {
    try {
        & $block
        if ($LASTEXITCODE -ne 0) { Fail "$label (exit $LASTEXITCODE)" } else { Ok }
    } catch {
        Fail "$label ($_)"
    }
}

Step "rustfmt"
$fmt = cargo fmt --all -- --check 2>&1
if ($LASTEXITCODE -eq 0) {
    Ok
} elseif ($fmt -match "not installed for the toolchain") {
    Skip "rustfmt not installed (rustup component add rustfmt)"
} else {
    $fmt | Select-Object -First 40
    Fail "cargo fmt --check (run 'cargo fmt --all')"
}

Step "clippy"
$clippy = cargo clippy --workspace --all-targets -- -D warnings 2>&1
if ($LASTEXITCODE -eq 0) {
    Ok
} elseif ($clippy -match "not installed for the toolchain") {
    Skip "clippy not installed (rustup component add clippy)"
} else {
    $clippy | Select-Object -Last 40
    Fail "clippy"
}

Step "tests (workspace)"
Invoke-Checked "cargo test --workspace" { cargo test --workspace --quiet }

Step "tests (kernel abi)"
Invoke-Checked "cargo test -p srcabi" { cargo test --manifest-path kernel/Cargo.toml -p srcabi --quiet }

$targets = rustc --print target-list

Step "linux target check"
$installed = rustup target list --installed 2>$null
if ($installed -contains "x86_64-unknown-linux-gnu") {
    # The executor is #[cfg(target_os = "linux")], so a Windows build never
    # compiles it. This type-checks it on every run.
    Invoke-Checked "cargo check --target x86_64-unknown-linux-gnu" {
        cargo check --workspace --target x86_64-unknown-linux-gnu --quiet
    }
} else {
    Skip "target x86_64-unknown-linux-gnu not installed"
}

Step "shell syntax"
$bash = $null
foreach ($candidate in @(
        (Join-Path $env:ProgramFiles "Git\bin\bash.exe"),
        (Join-Path ${env:ProgramFiles(x86)} "Git\bin\bash.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\Git\bin\bash.exe")
    )) {
    if ($candidate -and (Test-Path $candidate)) { $bash = $candidate; break }
}
if (-not $bash) {
    $cmd = Get-Command bash.exe -ErrorAction SilentlyContinue
    if ($cmd) { $bash = $cmd.Source }
}
if ($bash) {
    $shells = Get-ChildItem build, integrations, scripts -Recurse -File | Where-Object {
        if ($_.Extension -eq ".md") { return $false }
        try {
            $first = [System.IO.File]::ReadLines($_.FullName) | Select-Object -First 1
        } catch {
            return $false
        }
        return ($first -match '^#!.*(ba)?sh')
    }
    $shellFailed = 0
    foreach ($s in $shells) {
        $rel = (Resolve-Path -LiteralPath $s.FullName -Relative) -replace '^\.\\', '' -replace '\\', '/'
        & $bash -n $rel 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            Fail "bash -n $rel"
            $shellFailed = 1
        }
    }
    if ($shellFailed -eq 0) { Ok }
} else {
    Skip "bash not found (install Git for Windows)"
}

if (-not $Fast) {
    Step "kernel release build"
    if ($targets -contains "x86_64-unknown-none") {
        Push-Location kernel
        try {
            Invoke-Checked "kernel build" { cargo build --release --target x86_64-unknown-none --quiet }
        } finally {
            Pop-Location
        }
    } else {
        Skip "target x86_64-unknown-none not installed"
    }
}

Step "fastfetch"
Invoke-Checked "fastfetch" { cargo run --quiet -p fastfetch -- --no-color --art branding/ascii-art.txt | Out-Null }

Step "manifest inventory"
Invoke-Checked "srcos-runtime apps" { cargo run --quiet -p srcos-runtime -- apps | Out-Null }

Step "install smoke test (PE -> .srcapp)"
$probe = "C:\Windows\System32\notepad.exe"
if (Test-Path $probe) {
    $tmp = Join-Path $env:TEMP ("srcos-check-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Invoke-Checked "srcos-runtime install" {
            cargo run --quiet -p srcos-runtime -- install $probe --apps-dir $tmp --no-desktop --json | Out-Null
        }
        $manifest = Get-ChildItem -Path $tmp -Filter *.srcapp | Select-Object -First 1
        if (-not $manifest) {
            Fail "installer wrote no manifest"
        } else {
            Invoke-Checked "plan installed app" {
                cargo run --quiet -p srcos-runtime -- plan $manifest.FullName | Out-Null
            }
        }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
} else {
    Skip "no $probe to install"
}

Write-Host ""
if ($script:failed -ne 0) {
    Write-Host "check: FAILED" -ForegroundColor Red
    exit 1
}
Write-Host "check: all green" -ForegroundColor Green
