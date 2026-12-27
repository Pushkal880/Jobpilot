param(
    [Parameter(Mandatory=$true)]
    [string]$ExtensionId
)

$ErrorActionPreference = "Stop"

# Validate extension ID: exactly 32 lowercase letters
if ($ExtensionId -notmatch '^[a-z]{32}$') {
    Write-Error "Extension ID must be exactly 32 lowercase ASCII letters. Got: '$ExtensionId'"
    exit 1
}

# Paths
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ManifestSource = Join-Path $ScriptDir "native-host-manifest.json"
$TargetDir = Join-Path (Join-Path $env:LOCALAPPDATA "JobPilot") "NativeMessagingHost"
$ManifestTarget = Join-Path $TargetDir "com.jobpilot.host.json"

# Find the built native host binary (workspace target is at repo root)
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir "..\..\..")).Path
$HostExe = Join-Path (Join-Path $RepoRoot "target") "debug\jobpilot-native-host.exe"
if (-not (Test-Path $HostExe)) {
    $HostExe = Join-Path (Join-Path $RepoRoot "target") "release\jobpilot-native-host.exe"
}
if (-not (Test-Path $HostExe)) {
    Write-Error "Cannot find jobpilot-native-host.exe. Run 'cargo build' first."
    exit 1
}
$HostExeAbsolute = (Resolve-Path $HostExe).Path

# Create target directory
if (-not (Test-Path $TargetDir)) {
    New-Item -ItemType Directory -Force $TargetDir | Out-Null
}

# Write manifest with real values
$Manifest = @{
    name = "com.jobpilot.host"
    description = "JobPilot Native Messaging Host"
    path = $HostExeAbsolute
    type = "stdio"
    allowed_origins = @("chrome-extension://$ExtensionId/")
} | ConvertTo-Json -Depth 5
$Manifest | Out-File -FilePath $ManifestTarget -Encoding utf8

# Register in Windows registry (HKCU — no admin required)
$RegPath = "HKCU:\Software\Google\Chrome\NativeMessagingHosts\com.jobpilot.host"
if (-not (Test-Path $RegPath)) {
    New-Item -Path $RegPath -Force | Out-Null
}
Set-ItemProperty -Path $RegPath -Name "(Default)" -Value $ManifestTarget

Write-Host "Native Messaging host registered successfully."
Write-Host "  Manifest: $ManifestTarget"
Write-Host "  Binary:   $HostExeAbsolute"
Write-Host "  Extension ID: $ExtensionId"
Write-Host "  Registry: $RegPath"
Write-Host ""
Write-Host "Restart Chrome to pick up the new host."
