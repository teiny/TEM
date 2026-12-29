# Offline inventory from the Windows dependency graph and pinned license files.
[CmdletBinding()]
param([string]$OutputDir)
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$manifest = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..\Cargo.toml").Path
if (!$OutputDir) { $OutputDir = Join-Path (Split-Path -Parent $manifest) 'target\installer' }
$encoding = [Text.UTF8Encoding]::new($false, $true)
$previous = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = $encoding
    $json = & cargo metadata --manifest-path $manifest --offline --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE -ne 0) { throw 'Cargo needs the locked Windows packages in its local cache.' }
    $metadata = $json | ConvertFrom-Json
    # Metadata alone can include optional packages enabled by other platforms.
    $tree = & cargo tree --manifest-path $manifest --offline --locked --target $target --edges normal,build --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve the Windows dependency tree.' }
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
foreach ($source in Import-Csv -LiteralPath "$PSScriptRoot\licenses\sources.csv" -Encoding UTF8) {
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
        $vcs = Get-Content -LiteralPath "$dir\.cargo_vcs_info.json" -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($source.repository -cne $repo -or $source.commit -cnotmatch '^[0-9a-f]{40}$' -or $source.commit -cne $vcs.git.sha1) {
            throw "Upstream source mismatch for $label"
        }
        [void]$index.AppendLine("  Commit  $($source.commit)")
        if ($source.files) {
            foreach ($name in $source.files.Split(';')) {
                if ($source.folder -notmatch '^[a-z0-9_-]+$' -or $name -notmatch '^LICENSE[-.A-Za-z0-9]*$') {
                    throw "Invalid license source for $label"
                }
                $local = Join-Path $PSScriptRoot "licenses\$($source.folder)\$name"
                $files += $local
                $links[$local] = if ($label -ceq 'seahash 4.1.0') {
                    'Debian copyright record (debian/copyright) from https://deb.debian.org/debian/pool/main/r/rust-seahash/rust-seahash_4.1.0-1.debian.tar.xz'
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
[void]$result.AppendLine("TEM $version - Third-party notices for $target")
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
