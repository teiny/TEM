# Run only on a disposable Windows host without Rust or an existing TEM install.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Harness
)
$ErrorActionPreference = 'Stop'
$Package = (Resolve-Path -LiteralPath $Package).Path
$Harness = (Resolve-Path -LiteralPath $Harness).Path
$app = Join-Path $env:LOCALAPPDATA 'Programs\TEM'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'TEM.lnk'
$registration = 'HKCU:\Software\TEM\Installer'
foreach ($item in @($app, $shortcut, $registration, "$env:LOCALAPPDATA\TEM")) {
    if (Test-Path -LiteralPath $item) { throw "Expected a clean profile, found $item" }
}
# The Windows rustup uninstaller finishes in a helper process.
for ($i = 0; $i -lt 30 -and (Get-Command rustup.exe -ErrorAction SilentlyContinue); $i++) {
    Start-Sleep -Seconds 1
}
if (Get-Command cargo.exe,rustc.exe,rustup.exe -ErrorAction SilentlyContinue) {
    throw 'Run on Windows without Rust installed.'
}
Write-Host "Testing Windows $([Environment]::OSVersion.Version), no Rust tools detected."
Write-Host "MSI signature status $((Get-AuthenticodeSignature -FilePath $Package).Status)"

function Invoke-TemInstaller([string]$operation) {
    $log = Join-Path $env:TEMP "tem-msi-$operation.log"
    $proc = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -Wait -PassThru -WindowStyle Hidden `
        -ArgumentList "/$operation `"$Package`" /qn /norestart /l*v `"$log`""
    if ($proc.ExitCode -ne 0) {
        Select-String -LiteralPath $log -Pattern 'Return value 3|error [0-9]+' -Context 2,1
        throw "Windows Installer failed ($($proc.ExitCode))."
    }
}

Invoke-TemInstaller i
try {
    foreach ($item in @($shortcut, $registration, "$app\tem.exe", "$app\LICENSE", "$app\THIRD-PARTY-NOTICES.txt")) {
        if (!(Test-Path -LiteralPath $item)) { throw "Missing installed item $item" }
    }
    $env:TEM_INSTALLED_EXE = "$app\tem.exe"
    & $Harness --ignored --exact ssh::auth_tests::installed::installed_desktop_round_trip --nocapture |
        Tee-Object -Variable report
    if ($LASTEXITCODE -ne 0 -or !($report -match '1 passed')) { throw 'Installed SSH test failed' }
} finally {
    Remove-Item Env:TEM_INSTALLED_EXE -ErrorAction SilentlyContinue
    Invoke-TemInstaller x
}
foreach ($item in @("$app\tem.exe","$app\LICENSE","$app\THIRD-PARTY-NOTICES.txt",$shortcut)) {
    if (Test-Path -LiteralPath $item) { throw "Installer left $item behind" }
}
if (Get-ItemProperty -LiteralPath $registration -Name Version -ErrorAction SilentlyContinue) {
    throw 'Installer registration was not removed'
}
Write-Host 'Per-user install, SSH connection and uninstall passed.'
