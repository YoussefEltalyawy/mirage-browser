[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$Version,
  [string]$SourceRoot = (Split-Path $PSScriptRoot -Parent),
  [string]$OutputDir = "target\release-package",
  [string]$MirageExe = "target\release\mirage.exe",
  [string]$Notes = "",
  [string]$Published = "",
  [string]$NodeRuntimeDir = "",
  [Parameter(Mandatory)][string]$SigningKeyPath
)

$ErrorActionPreference = "Stop"
if ($Version -notmatch '^\d+(\.\d+){0,3}$') { throw "Invalid release version: $Version" }
if (-not (Test-Path -LiteralPath $SigningKeyPath -PathType Leaf)) {
  throw "The app-update signing key file was not found."
}
$signingKey = (Resolve-Path -LiteralPath $SigningKeyPath).Path
$root = (Resolve-Path -LiteralPath $SourceRoot).Path
$exePath = if ([IO.Path]::IsPathRooted($MirageExe)) { $MirageExe } else { Join-Path $root $MirageExe }
$exe = (Resolve-Path -LiteralPath $exePath).Path
$outputPath = if ([IO.Path]::IsPathRooted($OutputDir)) { $OutputDir } else { Join-Path $root $OutputDir }
$output = $outputPath
New-Item -ItemType Directory -Force -Path $output | Out-Null
$output = (Resolve-Path -LiteralPath $output).Path
$staging = Join-Path $output ".Mirage-$Version-package"
$assetName = "Mirage-$Version-x64.zip"
$zipPath = Join-Path $output $assetName
$manifestPath = Join-Path $output "mirage-update.json"
$signaturePath = Join-Path $output "mirage-update.json.sig"

if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force }
if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
if (Test-Path -LiteralPath $manifestPath) { Remove-Item -LiteralPath $manifestPath -Force }
if (Test-Path -LiteralPath $signaturePath) { Remove-Item -LiteralPath $signaturePath -Force }
New-Item -ItemType Directory -Force -Path $staging | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $staging "Mirage.exe")

# Keep license and attribution material with binary distributions.
foreach ($noticeFile in @("LICENSE", "NOTICE.md", "THIRD_PARTY_NOTICES.md")) {
  $noticeSource = Join-Path $root $noticeFile
  if (Test-Path -LiteralPath $noticeSource -PathType Leaf) {
    Copy-Item -LiteralPath $noticeSource -Destination (Join-Path $staging $noticeFile)
  }
}
$noticesSource = Join-Path $root "third_party"
if (Test-Path -LiteralPath $noticesSource -PathType Container) {
  Copy-Item -LiteralPath $noticesSource -Destination (Join-Path $staging "third_party") -Recurse
}

$agentSource = Join-Path $root "agent"
$agentDestination = Join-Path $staging "agent"
if (-not (Test-Path -LiteralPath $agentSource -PathType Container)) {
  throw "The agent runtime directory was not found."
}
New-Item -ItemType Directory -Force -Path $agentDestination | Out-Null
foreach ($file in @("mirage-browser.mjs", "mirage-browser.cmd", "mirage-browser", "mirage-browser.exe")) {
  $source = Join-Path $agentSource $file
  if (Test-Path -LiteralPath $source -PathType Leaf) {
    Copy-Item -LiteralPath $source -Destination (Join-Path $agentDestination $file)
  }
}
foreach ($directory in @("sdk", "skill")) {
  $source = Join-Path $agentSource $directory
  if (Test-Path -LiteralPath $source -PathType Container) {
    Copy-Item -LiteralPath $source -Destination (Join-Path $agentDestination $directory) -Recurse
  }
}

$runtimeDestination = Join-Path $agentDestination "runtime"
if ([string]::IsNullOrWhiteSpace($NodeRuntimeDir)) {
  & (Join-Path $PSScriptRoot "fetch-node.ps1") -Destination $runtimeDestination
} else {
  $runtimeSource = (Resolve-Path -LiteralPath $NodeRuntimeDir).Path
  foreach ($file in @("node.exe", "LICENSE")) {
    if (-not (Test-Path -LiteralPath (Join-Path $runtimeSource $file) -PathType Leaf)) {
      throw "The Node runtime source is missing $file."
    }
  }
  New-Item -ItemType Directory -Force -Path $runtimeDestination | Out-Null
  foreach ($file in @("node.exe", "LICENSE")) {
    Copy-Item -LiteralPath (Join-Path $runtimeSource $file) -Destination (Join-Path $runtimeDestination $file)
  }
}
if (-not (Test-Path -LiteralPath (Join-Path $runtimeDestination "node.exe") -PathType Leaf)) {
  throw "The bundled Node runtime was not found."
}
if (-not (Test-Path -LiteralPath (Join-Path $runtimeDestination "LICENSE") -PathType Leaf)) {
  throw "The bundled Node runtime license was not found."
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory(
  $staging,
  $zipPath,
  [System.IO.Compression.CompressionLevel]::Optimal,
  $false
)
$zip = Get-Item -LiteralPath $zipPath
$sha256 = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
if ([string]::IsNullOrWhiteSpace($Published)) {
  $Published = [DateTimeOffset]::UtcNow.ToString("o")
}
$manifest = [ordered]@{
  version = $Version
  asset = $assetName
  size = [long]$zip.Length
  sha256 = $sha256
  notes = $Notes
  published = $Published
}
$json = ConvertTo-Json -InputObject $manifest -Compress
[System.IO.File]::WriteAllText($manifestPath, $json, [System.Text.UTF8Encoding]::new($false))

$null = Get-Command openssl -ErrorAction Stop
& openssl dgst -sha256 -sign $signingKey -out $signaturePath $manifestPath
if ($LASTEXITCODE -ne 0) { throw "OpenSSL failed to sign the update manifest." }
Remove-Item -LiteralPath $staging -Recurse -Force

Write-Output "Packaged $assetName"
Write-Output "Manifest: $manifestPath"
Write-Output "Signature: $signaturePath"
