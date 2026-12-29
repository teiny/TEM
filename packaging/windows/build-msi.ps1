# Offline, per-user x64 package. Only Windows Installer and MakeCab are required.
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
$files = [ordered]@{
    TemExe = @((Get-Item -LiteralPath $Executable), 'tem.exe')
    TemLicense = @((Get-Item -LiteralPath "$root\LICENSE"), 'LICENSE')
    TemNotices = @((Get-Item -LiteralPath $Notices), 'NOTICES.TXT|THIRD-PARTY-NOTICES.txt')
}
# Do not label an ARM64 or 32-bit build as an x64 installer.
$pe = [IO.BinaryReader]::new($files.TemExe[0].OpenRead())
try {
    $pe.BaseStream.Position = 0x3c
    $pe.BaseStream.Position = $pe.ReadUInt32()
    if ($pe.ReadUInt32() -ne 0x4550 -or $pe.ReadUInt16() -ne 0x8664) {
        throw 'Expected a Windows x64 executable.'
    }
} finally { $pe.Dispose() }
$output = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir))
$package = Join-Path $output.FullName "TEM-$version-x64.msi"
$work = New-Item -ItemType Directory -Path (Join-Path $output.FullName ([guid]::NewGuid().ToString('N')))

# IDT table exports are ASCII with tab-separated columns and CRLF line endings.
function Add-MsiTable([string]$name, [string]$columns, [string]$types, [string]$keys, [string[]]$rows) {
    $lines = @($columns, $types, "$name $keys") -replace ' ', "`t"
    # Reserve ~ for a literal semicolon in MSI list-valued properties.
    $lines += $rows -replace ';', "`t" -replace '~', ';'
    [IO.File]::WriteAllText("$work\$name.idt", ($lines -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)
    $db.Import($work.FullName, "$name.idt")
}

$installer = $db = $summary = $view = $record = $null
$committed = $false
try {
    # Keep every MakeCab input name ASCII, including when building from a Unicode path.
    $ddf = @('.Set CabinetNameTemplate=tem.cab', '.Set DiskDirectory1=.', '.Set MaxDiskSize=0',
             '.Set Cabinet=on', '.Set Compress=on', '.Set CompressionType=MSZIP')
    $sequence = 0
    $rows = foreach ($id in $files.Keys) {
        $source, $name = $files[$id]
        Copy-Item -LiteralPath $source.FullName -Destination "$work\$id"
        $ddf += $id
        $sequence++
        "$id;Application;$name;$($source.Length);;;512;$sequence"
    }
    [IO.File]::WriteAllLines("$work\tem.ddf", $ddf, [Text.Encoding]::ASCII)
    Push-Location -LiteralPath $work.FullName
    try {
        & "$env:SystemRoot\System32\makecab.exe" /F tem.ddf | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "MakeCab failed ($LASTEXITCODE)." }
    } finally { Pop-Location }

    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = $installer.OpenDatabase("$work\tem.msi", 3)
    $summary = $db.GetType().InvokeMember('SummaryInformation', 'GetProperty', $null, $db, @(20))
    # Word count 10 selects compressed source and per-user installation without elevation.
    $info = @{ 1=1252; 2='Installation Database'; 3='TEM'; 4='TEM contributors'; 7='x64;1033';
               9=[guid]::NewGuid().ToString('B').ToUpperInvariant(); 14=500; 15=10 }
    foreach ($id in $info.Keys) {
        $summary.GetType().InvokeMember('Property', 'SetProperty', $null, $summary, @($id, $info[$id]))
    }
    $summary.Persist()

    # Preserve upgrade and component identities across builds. Give each build a new product code.
    $upgrade = '{ABBE5029-D26B-4F7B-8D0A-019E866A1D40}'
    $product = [guid]::NewGuid().ToString('B').ToUpperInvariant()
    Add-MsiTable Property 'Property Value' 's72 l0' Property @(
        'ProductName;TEM', 'Manufacturer;TEM contributors', 'ProductLanguage;1033',
        "ProductVersion;$version", "ProductCode;$product", "UpgradeCode;$upgrade",
        'ARPNOMODIFY;1', 'ARPNOREPAIR;1', 'SecureCustomProperties;OLDPRODUCTS~NEWERPRODUCTS'
    )
    Add-MsiTable Upgrade 'UpgradeCode VersionMin VersionMax Language Attributes Remove ActionProperty' `
        's38 S20 S20 S255 i4 S255 s72' 'UpgradeCode VersionMin VersionMax Language Attributes' @(
        "$upgrade;;$version;;512;;OLDPRODUCTS", "$upgrade;$version;;;2;;NEWERPRODUCTS"
    )
    Add-MsiTable LaunchCondition 'Condition Description' 's255 l255' Condition @(
        'Installed OR NOT NEWERPRODUCTS;A newer version of TEM is already installed.'
    )
    Add-MsiTable Directory 'Directory Directory_Parent DefaultDir' 's72 S72 l255' Directory @(
        'TARGETDIR;;SourceDir', 'LocalAppDataFolder;TARGETDIR;.', 'Programs;LocalAppDataFolder;Programs',
        'INSTALLDIR;Programs;TEM', 'ProgramMenuFolder;TARGETDIR;.'
    )
    Add-MsiTable Feature 'Feature Feature_Parent Title Description Display Level Directory_ Attributes' `
        's38 S38 L64 L255 I2 i2 S72 i2' Feature 'Main;;TEM;;1;1;INSTALLDIR;0'
    Add-MsiTable Component 'Component ComponentId Directory_ Attributes Condition KeyPath' `
        's72 S38 s72 i2 S255 S72' Component 'Application;{670201BD-DC16-44F2-9ED5-DF73DF70FC75};INSTALLDIR;260;;InstalledVersion'
    Add-MsiTable FeatureComponents 'Feature_ Component_' 's38 s72' 'Feature_ Component_' 'Main;Application'
    Add-MsiTable Registry 'Registry Root Key Name Value Component_' 's72 i2 l255 L255 L0 s72' Registry `
        'InstalledVersion;1;Software\TEM\Installer;Version;[ProductVersion];Application'
    Add-MsiTable File 'File Component_ FileName FileSize Version Language Attributes Sequence' `
        's72 s72 l255 i4 S72 S20 I2 i4' File $rows
    Add-MsiTable Shortcut 'Shortcut Directory_ Name Component_ Target Arguments Description Hotkey Icon_ IconIndex ShowCmd WkDir' `
        's72 s72 l128 s72 s72 S255 L255 I2 S72 I2 I2 S72' Shortcut `
        'StartMenu;ProgramMenuFolder;TEM;Application;[#TemExe];;TEM;;;;1;INSTALLDIR'
    Add-MsiTable Media 'DiskId LastSequence DiskPrompt Cabinet VolumeLabel Source' `
        'i2 i4 L64 S255 S32 S72' DiskId "1;$sequence;;#tem.cab;;"

    $common = @('FindRelatedProducts;;25', 'LaunchConditions;;100', 'CostInitialize;;800',
                'FileCost;;900', 'CostFinalize;;1000')
    Add-MsiTable InstallUISequence 'Action Condition Sequence' 's72 S255 I2' Action ($common + 'ExecuteAction;;1300')
    Add-MsiTable InstallExecuteSequence 'Action Condition Sequence' 's72 S255 I2' Action ($common + @(
        'InstallValidate;;1400', 'InstallInitialize;;1500', 'RemoveExistingProducts;;1501',
        'ProcessComponents;;1600', 'UnpublishFeatures;;1800', 'RemoveRegistryValues;;2600',
        'RemoveShortcuts;;3200', 'RemoveFiles;;3500', 'InstallFiles;;4000', 'CreateShortcuts;;4500',
        'WriteRegistryValues;;5000', 'RegisterUser;;6000', 'RegisterProduct;;6100',
        'PublishFeatures;;6300', 'PublishProduct;;6400', 'InstallFinalize;;6600'
    ))
    $view = $db.OpenView('INSERT INTO `_Streams` (`Name`, `Data`) VALUES (?, ?)')
    $record = $installer.CreateRecord(2)
    $record.GetType().InvokeMember('StringData', 'SetProperty', $null, $record, @(1, 'tem.cab'))
    $record.SetStream(2, "$work\tem.cab")
    $view.Execute($record)
    $view.Close()
    $db.Commit()
    $committed = $true
} finally {
    foreach ($com in @($record, $view, $summary, $db, $installer)) {
        if ($null -ne $com) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($com) }
    }
    try {
        if ($committed) { Copy-Item -LiteralPath "$work\tem.msi" -Destination $package -Force }
    } finally {
        if ($work.Parent.FullName -eq $output.FullName) { Remove-Item -LiteralPath $work.FullName -Recurse -Force }
    }
}
Get-Item -LiteralPath $package
