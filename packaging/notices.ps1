# Offline inventory from the target's dependency graph and pinned license files.
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu', 'aarch64-apple-darwin', 'x86_64-apple-darwin')]
    [string]$Target,

    [Parameter(Mandatory)][string]$OutputDir
)
$ErrorActionPreference = 'Stop'
$manifest = Join-Path (Split-Path -Parent $PSScriptRoot) 'Cargo.toml'
$licenseRoot = Join-Path $PSScriptRoot 'windows/licenses'
$encoding = [Text.UTF8Encoding]::new($false, $true)
$previous = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = $encoding
    $cargoVersion = & cargo --version --verbose
    $hostTriple = (@($cargoVersion) -match '^host: \S+$') -replace '^host: '
    if ($LASTEXITCODE -ne 0 -or @($hostTriple).Count -ne 1) { throw 'Cannot determine the Cargo host platform.' }
    $platforms = @('--filter-platform', $Target)
    # Build scripts and proc macros may pull in host-only dependencies when cross-compiling.
    if ($hostTriple -cne $Target) { $platforms += @('--filter-platform', $hostTriple) }
    $json = & cargo metadata --manifest-path $manifest --offline --locked --format-version 1 @platforms
    if ($LASTEXITCODE -ne 0) { throw "Cargo needs the locked packages for $Target in its local cache." }
    $metadata = $json | ConvertFrom-Json
    # Metadata alone can include optional packages enabled by other platforms.
    $tree = & cargo tree --manifest-path $manifest --offline --locked --target $Target --edges normal,build --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) { throw "Cannot resolve the dependency tree for $Target." }
} finally { [Console]::OutputEncoding = $previous }

# Select the actual normal and build edges. Keep an ordinal order on both PS 5.1 and 7.
$seen = [Collections.Generic.HashSet[string]]::new()
foreach ($line in $tree) {
    if ($line -notmatch '^([\w-]+) v(\S+)') { throw 'Unexpected Cargo tree format.' }
    [void]$seen.Add("$($Matches[1]) $($Matches[2])")
}
$packages = @{}
foreach ($package in $metadata.packages) {
    $label = "$($package.name) $($package.version)"
    if ($package.id -eq $metadata.resolve.root) { $version = $package.version }
    elseif ($seen.Contains($label)) { $packages.Add($label, $package) }
}
$dependencies = [string[]]$packages.Keys
[Array]::Sort($dependencies, [StringComparer]::Ordinal)
if (!$version -or !$dependencies.Count -or $dependencies.Count + 1 -ne $seen.Count) { throw 'Incomplete Cargo dependency graph.' }

$index = [Text.StringBuilder]::new()
$inventory = [Collections.Generic.List[object]]::new()
$texts = [Text.StringBuilder]::new()
$references = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
$missing = [Collections.Generic.List[string]]::new()
$sources = @{}
foreach ($source in Import-Csv -LiteralPath (Join-Path $licenseRoot 'sources.csv') -Encoding UTF8) {
    $sources["$($source.name) $($source.version)"] = $source
}
foreach ($label in $dependencies) {
    $package = $packages[$label]
    $spdx = $package.license -replace '\s*/\s*', ' OR '
    if (!$spdx) { $spdx = 'Not declared' }
    $repo = $package.repository
    if ($repo -notmatch '^https?://[^/@\s]+/') { $repo = 'Not provided' }
    $inventory.Add([pscustomobject]@{
        Package = $package.name
        Version = $package.version
        License = $spdx
        Repository = $repo
    })
    [void]$index.AppendLine().AppendLine($label).AppendLine("  SPDX  $spdx").AppendLine("  Repository  $repo")

    $dir = [IO.Path]::GetDirectoryName($package.manifest_path)
    $declared = $package.license_file
    $hasLicense = $false
    # Retain nested notices for vendored code. Publish only package-relative paths.
    $files = [string[]]@([IO.Directory]::EnumerateFiles($dir, '*', [IO.SearchOption]::AllDirectories) |
        Where-Object { [IO.Path]::GetFileName($_) -match 'licen[cs]e|copying|copyright|notice|authors|patents|credits' -or
            $_.Substring($dir.Length + 1).Replace('\', '/') -eq $declared })
    [Array]::Sort($files, [StringComparer]::Ordinal)
    # Verify the crate's upstream revision before adding supplemental texts.
    $source = $sources[$label]
    $links = @{}
    if ($source) {
        $vcs = Get-Content -LiteralPath (Join-Path $dir '.cargo_vcs_info.json') -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($source.repository -cne $repo -or $source.commit -cnotmatch '^[0-9a-f]{40}$' -or $source.commit -cne $vcs.git.sha1) {
            throw "Upstream source mismatch for $label"
        }
        [void]$index.AppendLine("  Commit  $($source.commit)")
        if ($source.files) {
            $names = $source.files.Split(';')
            $fileReferences = @()
            if ($source.references) {
                $fileReferences = $source.references.Split(';')
                if ($fileReferences.Count -ne $names.Count) { throw "Invalid license references for $label" }
            }
            for ($i = 0; $i -lt $names.Count; $i++) {
                $name = $names[$i]
                if ($source.folder -notmatch '^[a-z0-9_-]+$' -or $name -notmatch '^LICENSE[-.A-Za-z0-9]*$') {
                    throw "Invalid license source for $label"
                }
                $local = Join-Path $licenseRoot "$($source.folder)/$name"
                $files += $local
                $links[$local] = if ($fileReferences.Count -and $fileReferences[$i]) {
                    $fileReferences[$i]
                } else { "$repo/blob/$($source.commit)/$name" }
            }
        }
    }
    foreach ($path in $files) {
        $relative = if ($links[$path]) { $links[$path] } else { $path.Substring($dir.Length + 1).Replace('\', '/') }
        $body = [IO.File]::ReadAllText($path, $encoding).Replace("`r`n", "`n").TrimEnd()
        if (!$body) { continue }
        if ($relative -eq $declared -or [IO.Path]::GetFileName($path) -match 'licen[cs]e|copying') {
            $hasLicense = $true
        }
        if (!$references.ContainsKey($body)) {
            $ref = 'Text {0:D4}' -f ($references.Count + 1)
            $references.Add($body, $ref)
            [void]$texts.AppendLine().AppendLine("===== $ref =====").AppendLine($body.Replace("`n", "`r`n"))
        }
        [void]$index.AppendLine("  [$($references[$body])]  $relative")
    }
    if (!$hasLicense) {
        $missing.Add($label)
        [void]$index.AppendLine("  Package  https://crates.io/crates/$($package.name)/$($package.version)")
        [void]$index.AppendLine('  MISSING LICENSE TEXT - check the upstream release before distribution.')
    }
}

$result = [Text.StringBuilder]::new()
[void]$result.AppendLine("TEM $version - Third-party notices for $Target")
[void]$result.AppendLine('This inventory includes resolved runtime and build dependencies, including procedural macros.')
[void]$result.AppendLine('It records declared licenses, bundled texts and linked upstream supplements. It does not certify license compliance.')
[void]$result.AppendLine("$($dependencies.Count) packages, $($references.Count) distinct texts. Packages missing license text  $($missing.Count)")
foreach ($label in $missing) { [void]$result.AppendLine("  - $label") }
[void]$result.AppendLine().AppendLine('PACKAGE INDEX').Append($index).AppendLine().AppendLine('PACKAGED TEXTS').Append($texts)
$output = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir))
$file = Join-Path $output.FullName 'THIRD-PARTY-NOTICES.txt'
[IO.File]::WriteAllText($file, $result.ToString(), $encoding)
$csv = if ($PSVersionTable.PSVersion.Major -lt 6) {
    $inventory | ConvertTo-Csv -NoTypeInformation
} else { $inventory | ConvertTo-Csv }
[IO.File]::WriteAllLines((Join-Path $output.FullName 'THIRD-PARTY.csv'), [string[]]$csv, $encoding)
if ($missing.Count) { throw "Missing license text for $($missing -join ', '). See the review list in the notices." }
Get-Item -LiteralPath $file
