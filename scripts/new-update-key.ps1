[CmdletBinding()]
param([string]$Repository = "YoussefEltalyawy/mirage-browser")

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$openssl = Get-Command openssl -ErrorAction SilentlyContinue
if (-not $openssl) {
  # Git for Windows ships OpenSSL outside PATH.
  foreach ($candidate in @("$env:ProgramFiles\Git\usr\bin\openssl.exe", "$env:ProgramFiles\Git\mingw64\bin\openssl.exe")) {
    if (Test-Path $candidate) { $openssl = Get-Command $candidate; break }
  }
}
if (-not $openssl) { throw "OpenSSL not found. Install Git for Windows or put openssl on PATH." }
$gh = Get-Command gh -ErrorAction Stop
$privateKey = Join-Path ([IO.Path]::GetTempPath()) ("mirage-update-signing-" + [guid]::NewGuid() + ".pem")
$publicDer = Join-Path ([IO.Path]::GetTempPath()) ("mirage-update-public-" + [guid]::NewGuid() + ".der")

try {
  & $openssl.Source genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out $privateKey
  if ($LASTEXITCODE -ne 0) { throw "OpenSSL failed to generate the RSA-3072 update key." }
  & $openssl.Source pkey -in $privateKey -pubout -outform DER -out $publicDer
  if ($LASTEXITCODE -ne 0) { throw "OpenSSL failed to export the update public key." }

  $privatePem = [IO.File]::ReadAllText($privateKey)
  $privatePem | & $gh.Source secret set MIRAGE_UPDATE_SIGNING_KEY --repo $Repository
  if ($LASTEXITCODE -ne 0) { throw "Could not set the MIRAGE_UPDATE_SIGNING_KEY repository secret." }

  $publicKey = [Convert]::ToBase64String([IO.File]::ReadAllBytes($publicDer))
  $updateKeyPath = Join-Path $root "app\src\update_key.txt"
  [IO.File]::WriteAllText($updateKeyPath, $publicKey, [Text.Encoding]::ASCII)
  Write-Output "Configured the MIRAGE_UPDATE_SIGNING_KEY repository secret. Commit app/src/update_key.txt, then push a v<version> tag to publish a signed release."
}
finally {
  Remove-Item -LiteralPath $privateKey, $publicDer -Force -ErrorAction SilentlyContinue
}
