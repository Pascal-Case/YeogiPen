#requires -Version 7.0
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Push-Location -LiteralPath $PSScriptRoot
try {
    $metadata = cargo metadata --locked --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Could not read Cargo.lock' }
    $package = $metadata.packages | Where-Object name -eq 'yeogipen'
    $target = 'x86_64-pc-windows'
    $hostTriple = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    if (-not $hostTriple.StartsWith($target)) { throw 'Select an x86_64 Windows Rust toolchain first.' }
    cargo build --locked --release
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }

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
            foreach ($name in 'README.md','LICENSE','Cargo.toml','Cargo.lock','package.ps1','build.rs','assets/YeogiPen.rc','assets/YeogiPen.ico') {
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
    Get-Item -LiteralPath $exe,$zipPath | Select-Object FullName,Length
}
finally { Pop-Location }
