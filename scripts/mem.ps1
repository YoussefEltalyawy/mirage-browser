# Prints memory of Mirage and its whole WebView2 process tree (private working set, MB).
$all = Get-CimInstance Win32_Process
$root = $all | Where-Object { $_.Name -eq "mirage.exe" } | Select-Object -First 1
if (-not $root) { Write-Error "mirage.exe not running"; exit 1 }
$ids = @($root.ProcessId); $frontier = @($root.ProcessId)
while ($frontier.Count) {
  $kids = $all | Where-Object { $frontier -contains $_.ParentProcessId }
  $frontier = @($kids | ForEach-Object { $_.ProcessId })
  $ids += $frontier
}
$perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains $_.IDProcess }
$rows = foreach ($p in $perf) {
  $cmd = ($all | Where-Object { $_.ProcessId -eq $p.IDProcess }).CommandLine
  $type = if ($cmd -match "--type=([\w-]+)") { $Matches[1] } elseif ($p.Name -like "mirage*") { "app" } else { "browser" }
  [pscustomobject]@{ Pid = $p.IDProcess; Type = $type; PrivateMB = [math]::Round($p.WorkingSetPrivate / 1MB, 1) }
}
$rows | Sort-Object Type | Format-Table -AutoSize
"TOTAL private working set: {0} MB across {1} processes" -f [math]::Round(($rows | Measure-Object PrivateMB -Sum).Sum, 1), $rows.Count
