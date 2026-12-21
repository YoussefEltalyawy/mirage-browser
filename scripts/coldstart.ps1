# Cold start of a release build, two numbers per run:
#   window: launch -> main window visible (shown immediately with Mica, no white flash)
#   chrome: launch -> chrome UI painted (first frame that differs from the blank window)
# Each run uses a fresh profile and process tree. OS disk caches may stay warm.
param([string]$Exe = "target\release\mirage.exe", [ValidateRange(1,100)][int]$Runs = 3, [switch]$Json)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class V {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public struct R { public int L, T, Ri, B; }
  public static IntPtr Find(uint pid) {
    IntPtr res = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); R r;
      if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.Ri - r.L > 300) { res = h; return false; }
      return true; }, IntPtr.Zero);
    return res;
  }
}
"@
[V]::SetProcessDPIAware() | Out-Null
function Probe($h) {
  $r = New-Object V+R; [V]::GetWindowRect($h, [ref]$r) | Out-Null
  $b = New-Object Drawing.Bitmap ($r.Ri - $r.L), ($r.B - $r.T)
  $g = [Drawing.Graphics]::FromImage($b)
  $dc = $g.GetHdc()
  $printed = [V]::PrintWindow($h, $dc, 2)
  $g.ReleaseHdc($dc)
  $g.Dispose()
  if (!$printed) { $b.Dispose(); throw "PrintWindow failed" }
  $sig = 0
  for ($y = 20; $y -lt [math]::Min(200, $b.Height); $y += 6) { for ($x = 10; $x -lt 300; $x += 6) { $c = $b.GetPixel($x, $y); $sig += $c.R + $c.G + $c.B } }
  $b.Dispose(); return $sig
}
$rows = for ($i = 0; $i -lt $Runs; $i++) {
  $root = Join-Path ([IO.Path]::GetTempPath()) ("mirage-cold-" + [guid]::NewGuid())
  New-Item -Type Directory $root | Out-Null
  $start = New-Object Diagnostics.ProcessStartInfo
  $start.FileName = (Resolve-Path $Exe).Path
  $start.UseShellExecute = $false
  $start.EnvironmentVariables["LOCALAPPDATA"] = $root
  $start.EnvironmentVariables["MIRAGE_DATA"] = Join-Path $root "Mirage"
  $start.EnvironmentVariables["MIRAGE_UI"] = "embedded"
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p = [Diagnostics.Process]::Start($start)
  try {
    $h = [IntPtr]::Zero
    while ($h -eq [IntPtr]::Zero) {
      if ($p.HasExited -or $sw.ElapsedMilliseconds -ge 20000) { throw 'Main window unavailable' }
      $h = [V]::Find([uint32]$p.Id)
    }
    $win = $sw.ElapsedMilliseconds
    $base = Probe $h
    while ([math]::Abs((Probe $h) - $base) -le 2000) {
      if ($p.HasExited -or $sw.ElapsedMilliseconds -ge 30000) { throw 'No chrome paint detected' }
      Start-Sleep -Milliseconds 10
    }
    [pscustomobject]@{ run = $i + 1; windowMs = $win; chromeMs = $sw.ElapsedMilliseconds }
    Start-Sleep -Milliseconds 1000
    [V]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    if (!$p.WaitForExit(10000) -or $p.ExitCode -ne 0) { throw 'Cold start failed to shut down cleanly' }
  } finally {
    if (!$p.HasExited) { taskkill.exe /PID $p.Id /T /F | Out-Null }
    $p.Dispose()
    for ($retry = 0; Test-Path -LiteralPath $root; $retry++) {
      Start-Sleep -Milliseconds 500
      try { Remove-Item -LiteralPath $root -Recurse -Force }
      catch { if ($retry -ge 20) { throw } }
    }
  }
}
if ($Json) { ConvertTo-Json -InputObject @($rows) }
else { ($rows | ForEach-Object { "window $($_.windowMs)ms / chrome $($_.chromeMs)ms" }) -join "; " }
