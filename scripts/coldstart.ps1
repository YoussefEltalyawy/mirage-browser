# Measures launch -> visible main window. Mirage shows its window only after the chrome UI has
# painted (ui_ready), so this is "time to interactive chrome".
param([string]$Exe = "target\release\mirage.exe", [int]$Runs = 3)
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class V {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static IntPtr Main;
  public struct R { public int L, T, Ri, B; }
  public static bool MainVisible(uint pid) {
    bool found = false;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      R r;
      if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.Ri - r.L > 300) { found = true; Main = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
$times = @()
for ($i = 0; $i -lt $Runs; $i++) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p = Start-Process -FilePath $Exe -PassThru
  while ($sw.ElapsedMilliseconds -lt 10000 -and -not [V]::MainVisible([uint32]$p.Id)) { Start-Sleep -Milliseconds 2 }
  $times += $sw.ElapsedMilliseconds
  Start-Sleep -Milliseconds 1500
  [V]::PostMessage([V]::Main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null  # WM_CLOSE
  $p.WaitForExit(5000) | Out-Null
  Start-Sleep -Milliseconds 800
}
"cold start to visible window (ms): " + ($times -join ", ")
