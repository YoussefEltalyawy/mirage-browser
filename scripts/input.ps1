# Real OS input for QA (CDP-injected input bypasses the host's input routing).
#   -Proc mirage -Click 300,40     click at client coords (logical px of the window's client area)
#   -Type "hello"                   type text into the focused element
#   -Keys "ctrl+t"                  key chords (space separated)
#   -Wheel -240 -At 600,400         mouse wheel at client coords
param([string]$Proc = "mirage", [int]$ProcId = 0, [string]$Drag, [string]$Move, [string]$Click, [string]$Type, [string]$Keys, [int]$Wheel = 0, [string]$At, [switch]$Right, [switch]$WaitForDrop)
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class I {
  public static bool WaitForDrop() {
    return System.Threading.Tasks.Task.Run(() => Console.ReadLine()).Wait(7000);
  }
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  public struct R { public int L, T, Ri, B; }
  public struct P { public int X, Y; }
  public static IntPtr Find(uint pid) { IntPtr res = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); R r;
      if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.Ri - r.L > 300) { res = h; return false; } return true; }, IntPtr.Zero);
    return res; }
}
"@
[I]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
$p = if ($ProcId -ne 0) { Get-Process -Id $ProcId } else { Get-Process -Name $Proc | Select-Object -First 1 }
$h = [I]::Find([uint32]$p.Id)
if ($h -eq [IntPtr]::Zero) { throw "Target window not found" }
if ([I]::GetForegroundWindow() -ne $h) {
  [I]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [I]::SetForegroundWindow($h) | Out-Null; [I]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 200
}
if ([I]::GetForegroundWindow() -ne $h) { throw "Could not focus target window" }
function ToScreen($xy) { $a = $xy.Split(","); $pt = New-Object I+P; $pt.X = [int]$a[0]; $pt.Y = [int]$a[1]; [I]::ClientToScreen($h, [ref]$pt) | Out-Null; return $pt }
if ($Move) { $pt = ToScreen $Move; [I]::SetCursorPos($pt.X, $pt.Y) | Out-Null; Start-Sleep -Milliseconds 30; $pt.X += 1; [I]::SetCursorPos($pt.X, $pt.Y) | Out-Null; Start-Sleep -Milliseconds 100 }
if ($Click) {
  $pt = ToScreen $Click; [I]::SetCursorPos($pt.X - 3, $pt.Y) | Out-Null; Start-Sleep -Milliseconds 40; [I]::SetCursorPos($pt.X, $pt.Y) | Out-Null; Start-Sleep -Milliseconds 60
  if ($Right) { [I]::mouse_event(0x08, 0, 0, 0, [UIntPtr]::Zero); [I]::mouse_event(0x10, 0, 0, 0, [UIntPtr]::Zero) }
  else { [I]::mouse_event(0x02, 0, 0, 0, [UIntPtr]::Zero); [I]::mouse_event(0x04, 0, 0, 0, [UIntPtr]::Zero) }
  Start-Sleep -Milliseconds 150
}
if ($Wheel -ne 0) { $pt = ToScreen $At; [I]::SetCursorPos($pt.X, $pt.Y) | Out-Null; Start-Sleep -Milliseconds 50; [I]::mouse_event(0x0800, 0, 0, $Wheel, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150 }
if ($Type) { [System.Windows.Forms.SendKeys]::SendWait($Type); Start-Sleep -Milliseconds 150 }
if ($Keys) {
  $map = @{ ctrl=0x11; shift=0x10; alt=0x12; esc=0x1B; enter=0x0D; down=0x28; up=0x26; left=0x25; right=0x27; tab=0x09; f5=0x74; bs=0x08 }
  foreach ($chord in $Keys.Split(" ")) {
    $vks = @($chord.Split("+") | ForEach-Object { if ($map.ContainsKey($_)) { $map[$_] } else { [byte][char]$_.ToUpper() } })
    foreach ($v in $vks) { [I]::keybd_event([byte]$v, 0, 0, [UIntPtr]::Zero) }
    [array]::Reverse($vks)
    foreach ($v in $vks) { [I]::keybd_event([byte]$v, 0, 2, [UIntPtr]::Zero) }
    Start-Sleep -Milliseconds 40
  }
}
if ($Drag) {
  $c = $Drag.Split(","); $a = ToScreen "$($c[0]),$($c[1])"; $b = ToScreen "$($c[2]),$($c[3])"
  [I]::SetCursorPos($a.X, $a.Y) | Out-Null; Start-Sleep -Milliseconds 80
  [I]::mouse_event(0x02, 0, 0, 0, [UIntPtr]::Zero)
  try {
    Start-Sleep -Milliseconds 60
    for ($i = 1; $i -le 12; $i++) { [I]::SetCursorPos([int]($a.X + ($b.X - $a.X) * $i / 12), [int]($a.Y + ($b.Y - $a.Y) * $i / 12)) | Out-Null; Start-Sleep -Milliseconds 16 }
    if ($WaitForDrop) {
      [Console]::WriteLine("At destination")
      if (-not [I]::WaitForDrop()) { throw "Timed out waiting to drop" }
    }
  } finally {
    [I]::mouse_event(0x04, 0, 0, 0, [UIntPtr]::Zero)
  }
  Start-Sleep -Milliseconds 100
}
