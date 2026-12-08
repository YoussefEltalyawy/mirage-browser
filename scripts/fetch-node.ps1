[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$Destination
)

$ErrorActionPreference = "Stop"

$version = "v24.23.0"
$url = "https://nodejs.org/dist/v24.23.0/node-v24.23.0-win-x64.zip"
$sha256 = "7f8cb5585b380e593928948c25f94dedea987f5f5a8d51fbbf3b2a1511cc8772"
$archiveRoot = "node-v24.23.0-win-x64"
$nodePath = Join-Path $Destination "node.exe"

if (Test-Path -LiteralPath $nodePath -PathType Leaf) {
  try {
    $installedVersion = (& $nodePath --version 2>$null | Select-Object -First 1).Trim()
    if ($LASTEXITCODE -eq 0 -and $installedVersion -eq $version) {
      return
    }
  } catch {
  }
}

$tempDir = Join-Path ([IO.Path]::GetTempPath()) ("mirage-node-" + [guid]::NewGuid().ToString("N"))
$zipPath = Join-Path $tempDir "node.zip"
$extractDir = Join-Path $tempDir "extracted"
try {
  New-Item -ItemType Directory -Path $tempDir | Out-Null
  Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zipPath
  $actualHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash
  if ($actualHash -ne $sha256) {
    throw "Node.js archive SHA256 mismatch. Expected $sha256, got $actualHash."
  }

  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $archive = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
  try {
    New-Item -ItemType Directory -Path $extractDir | Out-Null
    foreach ($entryName in @("$archiveRoot/node.exe", "$archiveRoot/LICENSE")) {
      $entry = $archive.GetEntry($entryName)
      if ($null -eq $entry) {
        throw "Node.js archive is missing $entryName."
      }
      $entryPath = Join-Path $extractDir ([IO.Path]::GetFileName($entryName))
      $entryStream = $entry.Open()
      try {
        $outputStream = [IO.File]::Create($entryPath)
        try {
          $entryStream.CopyTo($outputStream)
        } finally {
          $outputStream.Dispose()
        }
      } finally {
        $entryStream.Dispose()
      }
    }
  } finally {
    $archive.Dispose()
  }

  New-Item -ItemType Directory -Force -Path $Destination | Out-Null
  foreach ($file in @("node.exe", "LICENSE")) {
    Move-Item -LiteralPath (Join-Path $extractDir $file) -Destination (Join-Path $Destination $file) -Force
  }
} finally {
  if (Test-Path -LiteralPath $tempDir) {
    Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
  }
}
