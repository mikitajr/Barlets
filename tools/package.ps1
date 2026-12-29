#Requires -Version 7.2
# Local developer command. No upload, scheduler, elevation or machine installation.
[CmdletBinding()]
param([switch]$SignManifest)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'build-paths.ps1')
$PathMap = Get-BarletsPathMap $Root
$PreviousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$Stage = Join-Path $Root 'delivery/target/payload'
$Destination = if ($SignManifest) { Join-Path $Root 'dist' } else { Join-Path $Root 'dist/local' }
$Portable = Join-Path $Destination 'Barlets-portable-x64.zip'
$Installer = Join-Path $Destination 'BarletsSetup-x64.exe'

function Invoke-BarletsCargo([string[]]$Arguments) {
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed ($LASTEXITCODE)" }
}
function Read-BarletsMetadata([string]$Manifest) {
    Invoke-BarletsCargo @('metadata','--manifest-path',$Manifest,'--format-version','1','--offline','--locked',
        '--filter-platform','x86_64-pc-windows-msvc') | ConvertFrom-Json -Depth 100
}
function Find-BarletsDumpbin {
    $cmd = Get-Command dumpbin.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) { return $cmd.Source }
    $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        return (& $vswhere -latest -products '*' -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1)
    }
}
function Assert-BarletsRuntime([string]$Path) {
    if (!$Dumpbin) { return }
    $imports = & $Dumpbin /nologo /dependents $Path
    if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect application dependencies.' }
    if ($imports -match '^\s*(vcruntime|msvcp|msvcr|concrt|vcomp)\d+[^\s]*\.dll\s*$') {
        throw "$(Split-Path -Leaf $Path) requires the Visual C++ Redistributable"
    }
}

function Assert-BarletsVersion([string]$Path, [string]$ExpectedName, [string]$ExpectedVersion) {
    Assert-BarletsRuntime $Path
    Assert-BarletsBuildPaths $Path $PathMap
    $metadata = (Get-Item -LiteralPath $Path).VersionInfo
    if ($metadata.ProductName -cne 'Barlets' -or
        $metadata.OriginalFilename -cne $ExpectedName -or
        $metadata.FileVersion -cne $ExpectedVersion -or
        [string]::IsNullOrWhiteSpace($metadata.FileDescription)) {
        throw "Unexpected Windows version information in $ExpectedName (expected $ExpectedVersion)"
    }
}

function Assert-BarletsArchive([string]$Path, [string[]]$Names, [string]$Stage) {
    $expected = [Collections.Generic.HashSet[string]]::new($Names, [StringComparer]::Ordinal)
    $zip = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        foreach ($entry in $zip.Entries) {
            if (!$expected.Remove($entry.FullName)) { throw 'Unexpected entry in portable archive' }
            $source = Join-Path $Stage $entry.FullName
            if ($entry.Length -ne (Get-Item -LiteralPath $source).Length) { throw 'Portable file length changed' }
            $stream = $entry.Open()
            try {
                $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
                if ($actual -cne (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash) {
                    throw "Archive check failed for $($entry.FullName)"
                }
            } finally { $stream.Dispose() }
        }
        if ($expected.Count) { throw 'Incomplete portable archive' }
    } finally { $zip.Dispose() }
}

function Write-BarletsPortable([string]$Version, [string[]]$Components) {
    # The stable launcher stays put. Each upgrade stages a complete sibling
    # version and only commits current.json after the new window is healthy.
    $base = Join-Path $Root "delivery/target/portable-$Version"
    $slot = "versions/$Version-0000000000000000"
    $directory = Join-Path $base $slot
    $null = New-Item -ItemType Directory -Force -Path $directory
    $names = [Collections.Generic.List[string]]::new()
    foreach ($component in $Components) {
        Copy-Item -LiteralPath (Join-Path $Stage $component) -Destination (Join-Path $directory $component)
        $names.Add("$slot/$component")
    }
    Copy-Item -LiteralPath (Join-Path $Stage 'barlets-launch.exe') -Destination (Join-Path $base 'Barlets.exe')
    Copy-Item -LiteralPath (Join-Path $Stage 'barlets-feed.exe') -Destination (Join-Path $base 'barlets-feed.exe')
    $state = [ordered]@{
        schema = 1
        active = [ordered]@{ version = $Version; id = 0 }
        previous = $null
        options = [ordered]@{ startup = $false; desktop = $false }
        blocked = $null
    } | ConvertTo-Json -Compress -Depth 4
    [IO.File]::WriteAllText((Join-Path $base 'current.json'), $state)
    [IO.File]::WriteAllText((Join-Path $base '.barlets'), "Barlets / portable / schema 1`r`n")
    foreach ($entry in @('Barlets.exe','barlets-feed.exe','.barlets','current.json')) { $names.Add($entry) }
    $stream = [IO.File]::Open($Portable,[IO.FileMode]::Create,[IO.FileAccess]::Write,[IO.FileShare]::None)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream,[IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($name in $names) {
                $source = Join-Path $base $name
                $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,$source,$name,[IO.Compression.CompressionLevel]::Optimal)
            }
        } finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
    Assert-BarletsArchive $Portable $names.ToArray() $base
}

function Write-BarletsNotices([object[]]$Packages) {
    $out = [Text.StringBuilder]::new()
    [void]$out.AppendLine('Barlets / Third-party notices')
    [void]$out.AppendLine('Includes locked build and test dependencies for Windows x64.')
    $notices = [IO.File]::ReadAllText((Join-Path $Root 'assets/NOTICE.txt'))
    [void]$out.AppendLine().AppendLine($notices)
    # Keep every distinct notice verbatim and reference identical copies by group.
    $groups = [ordered]@{}
    foreach ($package in ($Packages | Where-Object { $_.source } | Sort-Object -Property id -Unique)) {
        $folder = Split-Path -Parent $package.manifest_path
        $files = @(Get-ChildItem -LiteralPath $folder -File | Where-Object {
            $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE|COPYRIGHT)' } | Sort-Object -Property Name)
        if ($package.name -eq 'oauth2' -and $package.version -eq '5.1.0' -and -not $files.Count) {
            if (!$notices.Contains('oauth2 5.1.0 / MIT')) { throw 'Missing oauth2 notice.' }
            continue
        }
        if (-not $files.Count) { throw "Missing license file for $($package.name) $($package.version)" }
        foreach ($file in $files) {
            $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
            if (-not $groups.Contains($hash)) {
                $groups[$hash] = @{ body = [IO.File]::ReadAllText($file.FullName); names = [Collections.Generic.List[string]]::new() }
            }
            $groups[$hash].names.Add("$($package.name) $($package.version) / $($package.license) / $($file.Name)")
        }
    }
    foreach ($group in $groups.Values) {
        [void]$out.AppendLine().AppendLine('------------------------------------------------------------')
        foreach ($name in $group.names) { [void]$out.AppendLine($name) }
        [void]$out.AppendLine().AppendLine($group.body)
    }
    [IO.File]::WriteAllText((Join-Path $Stage 'THIRD-PARTY-NOTICES.txt'), $out.ToString(), [Text.UTF8Encoding]::new($false))
}
Push-Location -LiteralPath $Root
try {
    if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
        throw 'Use an x64 MSVC Rust toolchain on x64 Windows.'
    }
    if ($env:CARGO_TARGET_DIR -or $env:CARGO_BUILD_TARGET) { throw 'Use the standard Cargo target folders for this packaging command.' }
    $env:CARGO_ENCODED_RUSTFLAGS = Get-BarletsBuildFlags $PathMap
    $Dumpbin = Find-BarletsDumpbin
    if (!$Dumpbin) { Write-Warning 'dumpbin.exe unavailable. Check Windows DLL dependencies before distribution.' }
    $toolchain = & rustc -vV
    if ($toolchain -notcontains 'host: x86_64-pc-windows-msvc') { throw 'Select the x86_64-pc-windows-msvc toolchain.' }
    $null = New-Item -ItemType Directory -Force -Path $Stage,$Destination
    $manifests = @('Cargo.toml','spotify/Cargo.toml','delivery/Cargo.toml')
    # Build exactly the packaged targets. A long-running measurement may own
    # measure.exe, and a normal package build does not require the publisher.
    $build = @('build','--locked','--release')
    Invoke-BarletsCargo ($build + @('--bin','barlets','--bin','barlets-feed','--bin','barlets-speed'))
    Invoke-BarletsCargo ($build + @('--manifest-path','spotify/Cargo.toml','--bin','barlets-spotify'))
    $delivery = $build + @('--manifest-path','delivery/Cargo.toml','--bin','barlets-launch','--bin','barlets-update')
    if ($SignManifest) { $delivery += @('--bin','barlets-publish') }
    Invoke-BarletsCargo $delivery
    $metadata = @($manifests | ForEach-Object { Read-BarletsMetadata $_ })
    $versions = @($metadata.packages | Where-Object { -not $_.source } | Select-Object -ExpandProperty version -Unique)
    if ($versions.Count -ne 1) { throw 'Align Barlets, Spotify and delivery package versions before staging.' }
    Write-BarletsNotices $metadata.packages
    $copy = [ordered]@{
        'barlets.exe' = 'target/release'
        'barlets-feed.exe' = 'target/release'
        'barlets-speed.exe' = 'target/release'
        'barlets-spotify.exe' = 'spotify/target/release'
        'barlets-update.exe' = 'delivery/target/release'
        'barlets-launch.exe' = 'delivery/target/release'
    }
    foreach ($component in $copy.GetEnumerator()) {
        $target = Join-Path $Stage $component.Key
        Copy-Item -LiteralPath (Join-Path $component.Value $component.Key) -Destination $target
        $original = if ($component.Key -eq 'barlets-launch.exe') { 'Barlets.exe' } else { $component.Key }
        Assert-BarletsVersion $target $original $versions[0]
    }
    $features = @('--manifest-path','delivery/Cargo.toml','--locked','--features','bundle','--bin','barlets-setup')
    Invoke-BarletsCargo (@('build','--release') + $features)
    Invoke-BarletsCargo (@('test','--release') + $features)
    Copy-Item -LiteralPath 'delivery/target/release/barlets-setup.exe' -Destination $Installer
    Assert-BarletsVersion $Installer 'BarletsSetup-x64.exe' $versions[0]
    $files = @($copy.Keys) + @('THIRD-PARTY-NOTICES.txt')
    Write-BarletsPortable $versions[0] $files
    if ($SignManifest) {
        $publisher = Join-Path $Root 'delivery/target/release/barlets-publish.exe'
        & $publisher sign
        if ($LASTEXITCODE -ne 0) { throw 'Local manifest signing failed.' }
        & $publisher verify
        if ($LASTEXITCODE -ne 0) { throw 'Local manifest verification failed.' }
        Invoke-BarletsCargo @('test','--manifest-path','delivery/Cargo.toml','--release','--locked','--lib',
            'signed_package_runs_with_the_update_file_lock','--','--ignored','--nocapture')
    } else {
        $test = Start-Process -FilePath $Installer -WindowStyle Hidden -ArgumentList '--verify-payload' -Wait -PassThru
        if ($test.ExitCode -ne 0) { throw 'Installer payload check failed.' }
    }
    $artifacts = @($Installer, $Portable)
    if ($SignManifest) { $artifacts += Join-Path $Destination 'barlets-stable.json' }
    $checksums = foreach ($artifact in $artifacts) {
        $size = (Get-Item -LiteralPath $artifact).Length
        $digest = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash
        Write-Host "$(Split-Path -Leaf $artifact)  $size bytes  SHA256 $digest"
        "$($digest.ToLowerInvariant())  $(Split-Path -Leaf $artifact)"
    }
    $sums = Join-Path $Destination 'SHA256SUMS.txt'
    [IO.File]::WriteAllText($sums, ($checksums -join "`n") + "`n", [Text.Encoding]::ASCII)
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $PreviousFlags
    Pop-Location
}
