# Local build only. No account login, cloud writes or application installation.
[CmdletBinding()]
param(
    [Guid]$DatabaseId,
    [string]$PanelName = 'stats',
    [string]$CollectorName = 'events',
    [string]$DatabaseName = 'barlets-stats',
    [ValidatePattern('^[0-9]+$')][string]$RateLimitNamespace = '1001'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($PanelName -eq $CollectorName) { throw 'Use different names for the private and public Workers.' }
. (Join-Path $PSScriptRoot '../tools/build-paths.ps1')
$paths = Get-BarletsPathMap (Split-Path -Parent $PSScriptRoot)
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$previousToolchain = $env:RUSTUP_TOOLCHAIN
Push-Location -LiteralPath $PSScriptRoot
try {
    $env:RUSTUP_TOOLCHAIN = 'stable'
    $flags = foreach ($entry in $paths.GetEnumerator()) {
        "--remap-path-prefix=$($entry.Key)=$($entry.Value)"
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    cargo build --locked --release --target wasm32-unknown-unknown --features browser
    if ($LASTEXITCODE) { throw 'Rust browser helper failed' }
    wasm-bindgen --target web --no-typescript --out-dir build-browser --out-name counts target/wasm32-unknown-unknown/release/barlets_analytics.wasm
    if ($LASTEXITCODE) { throw 'Browser bindings failed' }
    if (!(Select-String -Quiet -SimpleMatch '__wbg_init as default' -LiteralPath 'build-browser/counts.js')) {
        throw 'Verify the browser entry point before changing wasm-bindgen.'
    }
    foreach ($role in @('collector','panel')) {
        worker-build --release --no-opt --out-dir "build-$role" -- --locked --features $role
        if ($LASTEXITCODE) { throw "Worker build failed for $role" }
    }
    foreach ($role in @('browser','panel','collector')) {
        Get-ChildItem -LiteralPath "build-$role" -Recurse -File |
            Where-Object { $_.Extension -in '.js','.mjs','.wasm' } |
            ForEach-Object { Assert-BarletsBuildPaths $_.FullName $paths }
    }
    if ($DatabaseId -and $DatabaseId -ne [guid]::Empty) {
        foreach ($role in @('collector','panel')) {
            $config = [ordered]@{
                name = if ($role -eq 'panel') { $PanelName } else { $CollectorName }
                main = "./build-$role/index.js"
                compatibility_date = '2026-12-01'
                workers_dev = $true
                preview_urls = $false
                observability = @{ enabled = $false }
                d1_databases = @(@{
                    binding = 'DB'
                    database_id = $DatabaseId.ToString()
                    database_name = $DatabaseName
                    migrations_dir = './migrations'
                })
            }
            if ($role -eq 'collector') {
                $config.ratelimits = @(@{
                    name = 'LIMITER'
                    namespace_id = $RateLimitNamespace
                    simple = @{ limit = 20; period = 60 }
                })
            }
            [IO.File]::WriteAllText((Join-Path $PSScriptRoot "wrangler.local.$role.json"), ($config | ConvertTo-Json -Depth 6))
        }
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    $env:RUSTUP_TOOLCHAIN = $previousToolchain
    Pop-Location
}
