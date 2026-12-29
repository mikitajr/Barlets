# Loaded by package.ps1 for distribution builds. Never set machine-wide or user flags.
function Get-BarletsPathMap([string]$Root) {
    $paths = [ordered]@{}
    $paths[[IO.Path]::GetFullPath($env:USERPROFILE)] = '/builder'
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $paths[[IO.Path]::GetFullPath($cargoHome)] = '/cargo'
    $paths[[IO.Path]::GetFullPath($Root)] = '/barlets'
    return $paths
}

function Get-BarletsBuildFlags([Collections.IDictionary]$Paths) {
    # The unit separator keeps non-ASCII directories and spaces in a single argument.
    $flags = [Collections.Generic.List[string]]::new()
    if ($env:CARGO_ENCODED_RUSTFLAGS) {
        foreach ($flag in $env:CARGO_ENCODED_RUSTFLAGS.Split([char]31)) { $flags.Add($flag) }
    } elseif ($env:RUSTFLAGS) {
        foreach ($flag in ($env:RUSTFLAGS -split '\s+')) { if ($flag) { $flags.Add($flag) } }
    }
    # Encoded flags take precedence over .cargo/config.toml.
    $flags.Add('-Ctarget-feature=+crt-static')
    foreach ($entry in $Paths.GetEnumerator()) {
        $flags.Add("--remap-path-prefix=$($entry.Key)=$($entry.Value)")
    }
    return $flags -join [char]31
}

function Assert-BarletsBuildPaths([string]$Path, [Collections.IDictionary]$Paths) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    # Rust diagnostic paths are UTF-8. Also check UTF-16 resources at both byte alignments.
    $views = @(
        [Text.Encoding]::UTF8.GetString($bytes)
        [Text.Encoding]::Unicode.GetString($bytes)
        [Text.Encoding]::Unicode.GetString($bytes, 1, [Math]::Max(0, $bytes.Length - 1))
    )
    foreach ($prefix in $Paths.Keys) {
        foreach ($text in $views) {
            if ($text.Contains($prefix, [StringComparison]::OrdinalIgnoreCase) -or
                $text.Contains($prefix.Replace('\', '/'), [StringComparison]::OrdinalIgnoreCase)) {
                throw "$(Split-Path -Leaf $Path) contains a local build path"
            }
        }
    }
}
