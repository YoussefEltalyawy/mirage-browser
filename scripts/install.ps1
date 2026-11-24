# Installs Mirage for the current user (no admin needed):
#   - %LOCALAPPDATA%\Programs\Mirage\Mirage.exe
#   - Start Menu + Desktop shortcuts
#   - "Apps & features" entry with an uninstaller
#   - registered as a web browser (pick it under Settings > Apps > Default apps)
# Usage: powershell -ExecutionPolicy Bypass -File scripts/install.ps1 [-Exe target\release\mirage.exe]
param([string]$Exe = "target\release\mirage.exe")
$ErrorActionPreference = "Stop"

$src = Resolve-Path $Exe
$dir = Join-Path $env:LOCALAPPDATA "Programs\Mirage"
$dest = Join-Path $dir "Mirage.exe"
$version = "0.8.2"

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
