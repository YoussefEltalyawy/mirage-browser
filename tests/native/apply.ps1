# Apply only in the synthetic installation created by upgrade.mjs.
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
if ((Split-Path $env:LOCALAPPDATA -Leaf) -notlike 'mirage-native-*') { throw "Missing isolated profile" }
$install = Join-Path $env:LOCALAPPDATA 'Programs\Mirage'
$exe = Join-Path $install 'Mirage.exe'
$stage = Join-Path $install "update\$Version"
$updater = Join-Path $stage 'Mirage.exe'
$agent = 'agent\runtime\node.exe'
$state = Join-Path $env:MIRAGE_DATA 'app-update.json'

# Windows PowerShell on hosted runners may lack the Get-FileHash function.
function Get-Sha256([string]$Path) {
  $hash = [Security.Cryptography.SHA256]::Create()
  try {
    $file = [IO.File]::OpenRead((Resolve-Path -LiteralPath $Path).ProviderPath)
    try { [BitConverter]::ToString($hash.ComputeHash($file)) }
    finally { $file.Dispose() }
  } finally { $hash.Dispose() }
}

$before = Get-Sha256 $exe
$after = Get-Sha256 $updater
$runtime = Get-Sha256 (Join-Path $stage $agent)
if ($after -ne (Get-Sha256 'target\release\mirage.exe') -or $after -eq $before) {
  throw "Staged executable differs from the release build or matches the old client"
}

function Apply {
  # Exercise --wait-pid with a short-lived process owned by this test.
  $wait = Start-Process powershell.exe -ArgumentList '-NoProfile -Command Start-Sleep -Milliseconds 500' -PassThru -WindowStyle Hidden
  Start-Process $updater -ArgumentList @('--apply-update', ('"' + $install + '"'), '--wait-pid', $wait.Id) -PassThru
}
function Assert-Clean {
  foreach ($path in @('Mirage.old.exe', 'agent.old')) {
    if (Test-Path (Join-Path $install $path)) { throw "Leftover backup $path" }
  }
}

# Lock a real staged file to force failure after the EXE has been replaced.
$lock = [IO.File]::Open((Join-Path $stage $agent), 'Open', 'Read', 'None')
try {
  $failed = Apply
  $timer = [Diagnostics.Stopwatch]::StartNew()
  do {
    Start-Sleep -Milliseconds 200
    $errorText = (Get-Content -Raw $state | ConvertFrom-Json).error
    if ($timer.Elapsed.TotalSeconds -gt 40) { throw "No rollback recorded" }
  } until ($errorText)
  if ($errorText -notmatch '^copy staged agent file:' -or $errorText -match 'rollback failed') {
    throw "Unexpected rollback path: $errorText"
  }
  if ((Get-Sha256 $exe) -ne $before -or
      (Get-Content -Raw (Join-Path $install 'agent\baseline.txt')) -ne 'previous agent' -or
      @(Get-ChildItem (Join-Path $install 'agent')).Count -ne 1) {
    throw "Rollback did not restore the original installation"
  }
  Assert-Clean
} finally {
  $lock.Dispose()
  # fatal() intentionally displays a blocking MessageBox after recording the error.
  if ($failed -and !$failed.HasExited) { $failed.Kill(); $failed.WaitForExit() }
}
Write-Host 'Verified rollback after a mid-install copy failure'

# Retry the same staged update. Stable startup must remove both backups and staging.
$apply = Apply
try {
  if (!$apply.WaitForExit(45000) -or $apply.ExitCode -ne 0) { throw "Update apply failed" }
  $timer = [Diagnostics.Stopwatch]::StartNew()
  do {
    Start-Sleep -Milliseconds 500
    $running = Get-Process -Name Mirage -ErrorAction SilentlyContinue | Where-Object Path -eq $exe
    if ($timer.Elapsed.TotalSeconds -gt 75) { throw "Updated app failed stable startup" }
    $status = Get-Content -Raw $state | ConvertFrom-Json
  } until ($running -and !$status.staged -and !$status.dir -and !$status.error)
  Assert-Clean
  if ((Test-Path (Join-Path $install 'update')) -or
      (Get-Sha256 $exe) -ne $after -or
      (Get-Sha256 (Join-Path $install $agent)) -ne $runtime -or
      (Test-Path (Join-Path $install 'agent\baseline.txt'))) { throw "Incomplete upgrade" }
  # Get-Process does not retain a handle by default. Acquire it before closing
  # the window so ExitCode is still available after the process exits.
  $null = $running.Handle
  if (!$running.CloseMainWindow()) { throw 'Could not close updated app window' }
  if (!$running.WaitForExit(10000)) { throw 'Updated app did not exit' }
  if ($running.ExitCode -ne 0) { throw "Updated app exit code: $($running.ExitCode)" }
} finally {
  if (!$apply.HasExited) { $apply.Kill() }
  Get-Process -Name Mirage -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Stop-Process -Force
}
Write-Host 'Verified signed upgrade, restart and stable startup cleanup'
