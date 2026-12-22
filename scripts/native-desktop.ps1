# Configure the desktop for Windows features that depend on the Explorer shell.
# Run as the signed-in desktop user. Save your work and sign out/in after a change.
param([ValidateSet('Enable', 'Disable', 'Status')][string]$Mode = 'Status')

$ErrorActionPreference = 'Stop'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$key = "Registry::HKEY_USERS\$sid\Software\rs-shell"
$setting = 'NativeDesktop'

if ($Mode -eq 'Enable') {
    New-Item -Path $key -Force | Out-Null
    New-ItemProperty -LiteralPath $key -Name $setting -PropertyType DWord -Value 1 -Force | Out-Null
} elseif ($Mode -eq 'Disable') {
    if ($null -ne (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).NativeDesktop) {
        Remove-ItemProperty -LiteralPath $key -Name $setting
    }
}

$enabled = (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).NativeDesktop -eq 1
if ($enabled) {
    Write-Output 'NativeDesktop is enabled. Explorer will own the desktop and WinRust Topbar remains active.'
} else {
    Write-Output 'NativeDesktop is disabled. The saved ReplaceExplorer preference applies.'
}
if ($Mode -ne 'Status') {
    Write-Output 'Save your work, sign out, then sign back in before testing Snipping Tool.'
}
