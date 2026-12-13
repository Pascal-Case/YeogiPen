#requires -Version 7.0
param([string]$ReleaseTag)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Push-Location -LiteralPath $PSScriptRoot
try {
    $metadata = cargo metadata --locked --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Could not read Cargo.lock' }
    $package = $metadata.packages | Where-Object name -eq 'yeogipen'
    if ($PSBoundParameters.ContainsKey('ReleaseTag')) {
        if ($ReleaseTag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or $ReleaseTag -cne "v$($package.version)") {
            throw "Expected tag v$($package.version), got '$ReleaseTag'"
        }
        $sections = (Get-Content -LiteralPath 'CHANGELOG.md' -Raw) -csplit '(?m)^## '
        $matchesForTag = @($sections | Where-Object { ($_ -split '\r?\n', 2)[0] -ceq $ReleaseTag })
        if ($matchesForTag.Count -ne 1) { throw "Expected one CHANGELOG.md section for $ReleaseTag" }
        $releaseNotes = $matchesForTag[0].Substring($ReleaseTag.Length).Trim()
        if (!$releaseNotes) {
            throw "Expected one non-empty CHANGELOG.md section for $ReleaseTag"
        }
    }
    $target = 'x86_64-pc-windows'
    $hostTriple = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    if (-not $hostTriple.StartsWith($target)) { throw 'Select an x86_64 Windows Rust toolchain first.' }
    # Keep the Windows user profile out of embedded Rust source paths.
    $savedFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $flags = $savedFlags ?? (($env:RUSTFLAGS -split '\s+') -join [char]31)
        $remap = "--remap-path-prefix=$HOME=~"
        $env:CARGO_ENCODED_RUSTFLAGS = if ($flags) { "$flags$([char]31)$remap" } else { $remap }
        cargo build --locked --release
        if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }
    }
    finally { $env:CARGO_ENCODED_RUSTFLAGS = $savedFlags }

    $dir = Join-Path $PSScriptRoot 'build'
    [void][System.IO.Directory]::CreateDirectory($dir)
    $exe = Join-Path $dir 'YeogiPen.exe'
    Copy-Item -LiteralPath (Join-Path $metadata.target_directory 'release/yeogipen.exe') -Destination $exe

    $notices = foreach ($dep in $metadata.packages | Where-Object id -ne $package.id) {
        $licenses = Get-ChildItem -File -LiteralPath (Split-Path $dep.manifest_path) |
            Where-Object Name -Match '^LICENSE(-MIT(\.md)?|-UNICODE|\.md)?$'
        if (-not $licenses) { throw "Missing license notice for $($dep.name)" }
        "$($dep.name) $($dep.version)"
        foreach ($file in $licenses) {
            [IO.File]::ReadAllText($file.FullName).Trim()
        }
        ''
    }
    $noticePath = Join-Path $dir 'THIRD-PARTY-NOTICES.txt'
    $notices | Set-Content -LiteralPath $noticePath -Encoding utf8
    $zipPath = Join-Path $dir "YeogiPen-$($package.version)-windows-x64.zip"
    $stream = [IO.File]::Create($zipPath)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
        try {
            $files = @(
                'README.md', 'CHANGELOG.md', 'LICENSE', 'Cargo.toml', 'Cargo.lock', 'package.ps1', 'build.rs'
                'assets/YeogiPen.rc', 'assets/YeogiPen.ico', 'docs/RELEASING.md'
                'docs/assets/yeogipen.png', 'docs/assets/mentoring-example.png'
            )
            foreach ($name in $files) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,(Join-Path $PSScriptRoot $name),$name)
            }
            foreach ($file in Get-ChildItem -LiteralPath 'src' -Filter '*.rs' -File) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,$file.FullName,"src/$($file.Name)")
            }
            foreach ($file in $exe,$noticePath) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,$file,[IO.Path]::GetFileName($file))
            }
        }
        finally { $zip.Dispose() }
    }
    finally { $stream.Dispose() }
    $checksum = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    # Use LF so sha256sum on the Linux release runner reads the exact filename.
    "$checksum  $([IO.Path]::GetFileName($zipPath))`n" |
        Set-Content -LiteralPath "$zipPath.sha256" -Encoding ascii -NoNewline
    if ($ReleaseTag) {
        $releaseNotes | Set-Content -LiteralPath (Join-Path $dir 'release-notes.md') -Encoding utf8
    }
    Get-Item -LiteralPath $exe,$zipPath,"$zipPath.sha256" | Select-Object FullName,Length
}
finally { Pop-Location }
