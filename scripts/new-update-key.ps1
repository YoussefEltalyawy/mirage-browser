[CmdletBinding()]
param([string]$Repository = "YoussefEltalyawy/mirage-browser")

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$openssl = Get-Command openssl -ErrorAction Stop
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
  Write-Output "Configured the Mirage update signing public key and repository secret."
}
finally {
  Remove-Item -LiteralPath $privateKey, $publicDer -Force -ErrorAction SilentlyContinue
}
