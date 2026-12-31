# Offline Windows x64 ZIP that runs after extraction.
[CmdletBinding()]
param(
    [string]$Executable,
    [string]$OutputDir,
    [string]$Notices
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..").Path
if (!$Executable) { $Executable = Join-Path $root 'target\release\tem.exe' }
if (!$OutputDir) { $OutputDir = Join-Path $root 'target\installer' }
if (!$Notices) { $Notices = Join-Path $OutputDir 'THIRD-PARTY-NOTICES.txt' }
$manifest = Get-Content -LiteralPath "$root\Cargo.toml" -Raw -Encoding UTF8
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"\s*$') {
    throw 'Expected a numeric major.minor.patch package version in Cargo.toml.'
}
$version = $Matches[1]
$header = Get-Content -LiteralPath $Notices -TotalCount 4 -Encoding UTF8
if ($header[0] -cne "TEM $version - Third-party notices for x86_64-pc-windows-msvc" -or
    $header[3] -notmatch 'Packages missing license text  0$') {
    throw 'Regenerate matching third-party notices before packaging.'
}
$noticesFile = Get-Item -LiteralPath $Notices
$files = [ordered]@{
    'tem.exe' = Get-Item -LiteralPath $Executable
    'LICENSE' = Get-Item -LiteralPath "$root\LICENSE"
    'THIRD-PARTY-NOTICES.txt' = $noticesFile
    'THIRD-PARTY.csv' = Get-Item -LiteralPath (Join-Path $noticesFile.DirectoryName 'THIRD-PARTY.csv')
}
$pe = [IO.BinaryReader]::new($files['tem.exe'].OpenRead())
try {
    $pe.BaseStream.Position = 0x3c
    $pe.BaseStream.Position = $pe.ReadUInt32()
    if ($pe.ReadUInt32() -ne 0x4550 -or $pe.ReadUInt16() -ne 0x8664) {
        throw 'Expected a Windows x64 executable.'
    }
} finally { $pe.Dispose() }

Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$output = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir))
$package = Join-Path $output.FullName "TEM-$version-windows-x64-portable.zip"
$staging = Join-Path $output.FullName "$([guid]::NewGuid().ToString('N')).tmp"
try {
    $archive = [IO.Compression.ZipFile]::Open($staging, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in $files.Keys) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $files[$name].FullName, $name)
        }
        # Add the portable profile directory without reading any profile files.
        $profile = $archive.CreateEntry('.tem/')
        $profile.ExternalAttributes = 0x10
    } finally { $archive.Dispose() }
    Move-Item -LiteralPath $staging -Destination $package -Force
} finally {
    if ([IO.File]::Exists($staging)) { [IO.File]::Delete($staging) }
}
Get-Item -LiteralPath $package
