# Mesure : temps entre le lancement et la fenêtre visible, mémoire et CPU 5 s après. Usage : startup.ps1 <exe> [essais]
# Lancement normal, mais APPDATA est un dossier jetable avec engine_on=0 : le moteur ne touche pas à la sortie audio. Fermer SysSound avant (instance unique).
param([string]$Exe, [int]$N = 10)
Add-Type @'
using System;using System.Runtime.InteropServices;
public class B{public delegate bool CB(IntPtr h,IntPtr l);
[DllImport("user32")]public static extern bool EnumWindows(CB c,IntPtr l);
[DllImport("user32")]public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
public static bool Visible(uint pid){bool f=false;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)){f=true;return false;}return true;},IntPtr.Zero);return f;}}
'@
$env:APPDATA = Join-Path $env:TEMP 'syssound-bench-appdata'; New-Item -ItemType Directory -Force "$env:APPDATA\SysSound" | Out-Null; Set-Content "$env:APPDATA\SysSound\settings.txt" 'engine_on=0'
$ms = @(); $ws = @(); $pv = @(); $cpu = @()
for ($i = 0; $i -lt $N; $i++) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p = Start-Process $Exe -PassThru
  while (-not [B]::Visible($p.Id)) { if ($sw.ElapsedMilliseconds -gt 15000) { break }; Start-Sleep -Milliseconds 2 }
  $ms += $sw.Elapsed.TotalMilliseconds
  $c0 = $p.TotalProcessorTime.TotalMilliseconds
  Start-Sleep 3; $p.Refresh()
  $ws += $p.WorkingSet64 / 1MB; $pv += $p.PrivateMemorySize64 / 1MB; $cpu += $p.TotalProcessorTime.TotalMilliseconds
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 500
}
$s = $ms | Sort-Object
"{0}: fenetre visible médiane {1:N0} ms (min {2:N0}, max {3:N0}) | WS {4:N0} Mo | privé {5:N0} Mo | CPU total 3 s {6:N0} ms" -f (Split-Path $Exe -Leaf), $s[[int]($N/2)], $s[0], $s[-1], ($ws | Measure-Object -Average).Average, ($pv | Measure-Object -Average).Average, ($cpu | Measure-Object -Average).Average
