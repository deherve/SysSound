# CPU en régime établi, fenêtre visible (page Son) puis après 12 s. Usage : steady.ps1 <exe>
param([string]$Exe)
$env:APPDATA = Join-Path $env:TEMP 'syssound-bench-appdata'
$p = Start-Process $Exe -PassThru
Start-Sleep 6
$p.Refresh(); $a = $p.TotalProcessorTime.TotalMilliseconds; $t = Get-Date
Start-Sleep 10
$p.Refresh(); $b = $p.TotalProcessorTime.TotalMilliseconds
"{0}: CPU visible (10 s) {1:N2} % d'un coeur | WS {2:N0} Mo | privé {3:N0} Mo | threads {4}" -f (Split-Path $Exe -Leaf), (($b - $a) / ((Get-Date) - $t).TotalMilliseconds * 100), ($p.WorkingSet64 / 1MB), ($p.PrivateMemorySize64 / 1MB), $p.Threads.Count
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
