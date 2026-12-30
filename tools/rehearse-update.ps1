# Run after packaging a signed release. Build an unpublishable predecessor
# in target/, with the network transport replaced by the two local assets.
# All signature, length, version, digest and live handoff checks still run.
[CmdletBinding()]
param([switch]$BuildOnly, [switch]$TestOnly)
$ErrorActionPreference = 'Stop'
if ($BuildOnly -and $TestOnly) { throw 'Choose either BuildOnly or TestOnly.' }
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    $fixture = Join-Path $root 'target/rehearsal'
    if (-not $TestOnly) {
        & ./delivery/target/release/barlets-publish.exe verify
        if ($LASTEXITCODE) { throw 'Package a signed release first.' }
        $null = New-Item -ItemType Directory -Force -Path "$fixture/delivery"
        foreach ($name in @('src','assets','locales','.cargo','delivery/src')) {
            Copy-Item -LiteralPath $name -Destination $(if ($name -eq 'delivery/src') { "$fixture/delivery" } else { $fixture }) -Recurse -Force
        }
        foreach ($name in @('build.rs','build_i18n.rs','build_icon.rs','build_version.rs','barlets.manifest','delivery/build.rs','delivery/release.pub')) {
            Copy-Item -LiteralPath $name -Destination (Join-Path $fixture $name) -Force
        }
        foreach ($name in @('Cargo.toml','Cargo.lock','delivery/Cargo.toml','delivery/Cargo.lock')) {
            $text = Get-Content -Raw -LiteralPath $name
            $text = $text -replace '(name = "barlets(?:-delivery)?"\r?\nversion = ")[0-9.]+(")', '${1}0.0.0${2}'
            [IO.File]::WriteAllText((Join-Path $fixture $name), $text)
        }
        $name = Join-Path $fixture 'delivery/src/network.rs'
        $net = Get-Content -Raw -LiteralPath $name
        $start = $net.IndexOf('fn get(asset:')
        $end = $net.IndexOf('pub fn check(floor:')
        if ($start -lt 0 -or $end -le $start) { throw 'Unexpected network transport.' }
        $offline = @'
fn get(asset: Asset, mut sink: Bounded<'_, impl Write>) -> Result<()> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dist");
    let name = match asset {
        Asset::Manifest => MANIFEST_NAME,
        Asset::Installer(_) => INSTALLER_NAME,
    };
    let bytes = std::fs::read(dir.join(name)).map_err(|_| Check::Offline)?;
    sink.push(&bytes)
}
'@
        [IO.File]::WriteAllText($name, "#![allow(dead_code, unused_imports)]`n" + $net.Substring(0,$start) + $offline + "`n" + $net.Substring($end))
        $out = Join-Path $fixture 'target'
        cargo build --offline --locked --manifest-path "$fixture/Cargo.toml" --target-dir $out --bin barlets
        if ($LASTEXITCODE) { throw 'Could not build the test app.' }
        cargo build --offline --locked --manifest-path "$fixture/delivery/Cargo.toml" --target-dir $out --bin barlets-update --bin barlets-launch
        if ($LASTEXITCODE) { throw 'Could not build the test helper.' }
    }
    if (-not $BuildOnly) {
        if (Get-Process -Name barlets -ErrorAction SilentlyContinue) { throw 'Close Barlets for this interactive test.' }
        $previous = $env:BARLETS_UPDATE_LIVE
        try {
            $env:BARLETS_UPDATE_LIVE = '1'
            if (-not (Test-Path -LiteralPath "$fixture/target/debug/barlets.exe")) { throw 'Build the offline fixture before -TestOnly.' }
            cargo test --manifest-path delivery/Cargo.toml --locked --features bundle --lib rehearsal:: -- --ignored --nocapture --test-threads=1
            if ($LASTEXITCODE) { throw 'Live update test failed.' }
        } finally {
            $env:BARLETS_UPDATE_LIVE = $previous
        }
    }
} finally {
    Pop-Location
}
