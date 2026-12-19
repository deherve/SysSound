# CPU par thread entre 6 s et 16 s après le lancement. Usage : threads.ps1 <exe>
param([string]$Exe)
$env:APPDATA = Join-Path $env:TEMP 'syssound-bench-appdata'
$p = Start-Process $Exe -PassThru
Start-Sleep 6
$p.Refresh(); $a = @{}; $p.Threads | % { $a[$_.Id] = $_.TotalProcessorTime.TotalMilliseconds }
Start-Sleep 10
$p.Refresh()
$p.Threads | % { [pscustomobject]@{ Tid = $_.Id; Ms = [int]($_.TotalProcessorTime.TotalMilliseconds - $a[$_.Id]) } } | Sort-Object Ms -Descending | Select-Object -First 5 | ForEach-Object { "{0}: tid {1} {2} ms" -f (Split-Path $Exe -Leaf), $_.Tid, $_.Ms }
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
