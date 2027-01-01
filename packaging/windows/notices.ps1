# Keep the established Windows packaging entry point and output directory.
[CmdletBinding()]
param([string]$OutputDir)

$ErrorActionPreference = 'Stop'
$packaging = Split-Path -Parent $PSScriptRoot
if (!$OutputDir) { $OutputDir = Join-Path (Split-Path -Parent $packaging) 'target/installer' }
& (Join-Path $packaging 'notices.ps1') -Target 'x86_64-pc-windows-msvc' -OutputDir $OutputDir
