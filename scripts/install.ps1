# Installs Mirage for the current user (no admin needed):
#   - %LOCALAPPDATA%\Programs\Mirage\Mirage.exe
#   - Start Menu + Desktop shortcuts
#   - "Apps & features" entry with an uninstaller
#   - registered as a web browser (pick it under Settings > Apps > Default apps)
# Usage: powershell -ExecutionPolicy Bypass -File scripts/install.ps1 [-Exe target\release\mirage.exe] [-TestOnly]
param([string]$Exe = "target\release\mirage.exe", [switch]$TestOnly)
$ErrorActionPreference = "Stop"

$src = Resolve-Path $Exe
$repoRoot = Split-Path $PSScriptRoot -Parent
$cargoToml = Get-Content -Raw (Join-Path $repoRoot "app\Cargo.toml")
$versionMatch = [regex]::Match($cargoToml, '(?m)^\s*version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) { throw "Could not read Mirage's version from app/Cargo.toml." }
$version = $versionMatch.Groups[1].Value
$dir = Join-Path $env:LOCALAPPDATA "Programs\Mirage"
$dest = Join-Path $dir "Mirage.exe"

Add-Type @"
using System; using System.Runtime.InteropServices;
public static class CloseUtil { [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); }
"@
Get-Process -Name mirage -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $dest } | ForEach-Object {
  if ($_.MainWindowHandle -ne 0) { [CloseUtil]::PostMessage($_.MainWindowHandle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
  if (-not $_.WaitForExit(4000)) { Stop-Process -Id $_.Id -Force }
}
New-Item -ItemType Directory -Force -Path $dir | Out-Null
Copy-Item $src $dest -Force

# --- AI agent runtime (mirage-browser CLI + vendored ego SDK + skill) ---
$agentSrc = Join-Path (Split-Path $PSScriptRoot -Parent) "agent"
$agentDst = Join-Path $dir "agent"
if (Test-Path $agentSrc) {
  New-Item -ItemType Directory -Force -Path $agentDst | Out-Null
  foreach ($f in @("mirage-browser.mjs", "mirage-browser.cmd", "mirage-browser", "mirage-browser.exe")) {
    $p = Join-Path $agentSrc $f
    if (Test-Path $p) { Copy-Item $p (Join-Path $agentDst $f) -Force }
  }
  foreach ($sub in @("sdk", "skill")) {
    $s = Join-Path $agentSrc $sub
    if (Test-Path $s) { Copy-Item $s (Join-Path $agentDst $sub) -Recurse -Force }
  }
  try {
    & (Join-Path $PSScriptRoot "fetch-node.ps1") -Destination (Join-Path $agentDst "runtime")
  } catch {
    Write-Warning "Bundled Node runtime could not be installed; agents will use system Node.js 22+ if installed. $($_.Exception.Message)"
  }
  if (-not $TestOnly) {
    # Agent CLI on the user PATH (idempotent).
    $agentPath = $agentDst
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @($userPath -split ';' | Where-Object { $_ -ne '' })
    if ($entries -notcontains $agentPath) {
      [Environment]::SetEnvironmentVariable("Path", (($entries + $agentPath) -join ';'), "User")
      # Broadcast WM_SETTINGCHANGE so new shells pick up the PATH.
      Add-Type @"
using System; using System.Runtime.InteropServices;
public static class EnvNotify {
  [DllImport("user32.dll", SetLastError=true, CharSet=CharSet.Auto)]
  public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint msg, UIntPtr wParam, string lParam, uint flags, uint timeout, out UIntPtr result);
}
"@
      $r = [UIntPtr]::Zero
      [void][EnvNotify]::SendMessageTimeout([IntPtr]0xffff, 0x001A, [UIntPtr]::Zero, "Environment", 2, 5000, [ref]$r)
    }
    # Entry skill for agent hosts (~/.agents always; ~/.claude when present).
    $skillSrc = Join-Path $agentSrc "skill\mirage-browser\SKILL.md"
    if (Test-Path $skillSrc) {
      $skillRoots = @((Join-Path $env:USERPROFILE ".agents\skills"))
      if (Test-Path (Join-Path $env:USERPROFILE ".claude")) {
        $skillRoots += (Join-Path $env:USERPROFILE ".claude\skills")
      }
      foreach ($root in $skillRoots) {
        $dst = Join-Path $root "mirage-browser"
        $managed = Join-Path $dst ".mirage-managed"
        $existing = Join-Path $dst "SKILL.md"
        if (-not (Test-Path $existing) -or (Test-Path $managed)) {
          New-Item -ItemType Directory -Force -Path $dst | Out-Null
          Copy-Item $skillSrc $existing -Force
          Set-Content -Path $managed -Value "installed by Mirage $version" -Encoding ASCII
        }
      }
    }
  }
}

if ($TestOnly) {
  Write-Output "Installed Mirage $version to $dest (test-only; user integrations unchanged)"
  return
}

# Shortcuts
$shell = New-Object -ComObject WScript.Shell
foreach ($lnk in @((Join-Path ([Environment]::GetFolderPath("Programs")) "Mirage.lnk"), (Join-Path ([Environment]::GetFolderPath("Desktop")) "Mirage.lnk"))) {
  $s = $shell.CreateShortcut($lnk)
  $s.TargetPath = $dest
  $s.WorkingDirectory = $dir
  $s.IconLocation = "$dest,0"
  $s.Description = "Mirage browser"
  $s.Save()
}
ie4uinit.exe -show | Out-Null

# Uninstaller
$uninstall = Join-Path $dir "uninstall.ps1"
@'
$ErrorActionPreference = "SilentlyContinue"
Get-Process -Name mirage | Where-Object { $_.Path -like "$env:LOCALAPPDATA\Programs\Mirage\*" } | Stop-Process -Force
Remove-Item (Join-Path ([Environment]::GetFolderPath("Programs")) "Mirage.lnk"), (Join-Path ([Environment]::GetFolderPath("Desktop")) "Mirage.lnk")
foreach ($k in "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Mirage", "HKCU:\Software\Clients\StartMenuInternet\Mirage", "HKCU:\Software\Classes\MirageHTML") { Remove-Item $k -Recurse -Force }
Remove-ItemProperty "HKCU:\Software\RegisteredApplications" -Name "Mirage"
Start-Process cmd -ArgumentList "/c timeout 2 >nul & rmdir /s /q `"$env:LOCALAPPDATA\Programs\Mirage`"" -WindowStyle Hidden
# Browsing data stays in %LOCALAPPDATA%\Mirage (delete it to remove history, cookies and extensions).
'@ | Set-Content -Path $uninstall -Encoding UTF8

function Set-Key($path, $values) {
  New-Item -Path $path -Force | Out-Null
  foreach ($k in $values.Keys) { Set-ItemProperty -Path $path -Name $k -Value $values[$k] }
}
$cmd = "`"$dest`" `"%1`""
$u = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Mirage"
Set-Key $u @{ DisplayName = "Mirage"; DisplayVersion = $version; Publisher = "Mirage"; DisplayIcon = "$dest,0"; InstallLocation = $dir;
  UninstallString = "powershell -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$uninstall`""; NoModify = 1; NoRepair = 1 }
Set-ItemProperty $u -Name EstimatedSize -Value ([int]((Get-Item $dest).Length / 1KB)) -Type DWord

# Browser registration (shows Mirage in Default apps)
Set-Key "HKCU:\Software\Classes\MirageHTML" @{ "(default)" = "Mirage HTML Document"; FriendlyTypeName = "Mirage HTML Document" }
Set-Key "HKCU:\Software\Classes\MirageHTML\DefaultIcon" @{ "(default)" = "$dest,0" }
Set-Key "HKCU:\Software\Classes\MirageHTML\shell\open\command" @{ "(default)" = $cmd }
$c = "HKCU:\Software\Clients\StartMenuInternet\Mirage"
Set-Key $c @{ "(default)" = "Mirage" }
Set-Key "$c\DefaultIcon" @{ "(default)" = "$dest,0" }
Set-Key "$c\shell\open\command" @{ "(default)" = "`"$dest`"" }
Set-Key "$c\Capabilities" @{ ApplicationName = "Mirage"; ApplicationDescription = "A fast, minimal browser"; ApplicationIcon = "$dest,0" }
Set-Key "$c\Capabilities\StartMenu" @{ StartMenuInternet = "Mirage" }
Set-Key "$c\Capabilities\URLAssociations" @{ http = "MirageHTML"; https = "MirageHTML" }
Set-Key "$c\Capabilities\FileAssociations" @{ ".htm" = "MirageHTML"; ".html" = "MirageHTML"; ".pdf" = "MirageHTML"; ".svg" = "MirageHTML" }
Set-Key "HKCU:\Software\RegisteredApplications" @{ Mirage = "Software\Clients\StartMenuInternet\Mirage\Capabilities" }

Write-Output "Installed Mirage $version to $dest"
