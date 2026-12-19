# Temps interne de chaque étape du démarrage (build avec trace). Usage : trace.ps1 <exe> [essais]
param([string]$Exe, [int]$N = 3)
$env:APPDATA = Join-Path $env:TEMP 'syssound-bench-appdata'
$env:SYSSOUND_TRACE = Join-Path $env:TEMP 'syssound-trace.txt'
for ($i = 0; $i -lt $N; $i++) {
  Remove-Item $env:SYSSOUND_TRACE -ErrorAction SilentlyContinue
  $p = Start-Process $Exe -PassThru
  Start-Sleep 3
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  ((Get-Content $env:SYSSOUND_TRACE | Select-Object -First 14) -join '  ')
  Start-Sleep -Milliseconds 700
}
