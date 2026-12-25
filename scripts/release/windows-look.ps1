# Do the files for Windows start, on a real one? The installer and the plain folder, each for a few seconds.
param([string]$from = "release")
$ErrorActionPreference = "Stop"
Add-Type @"
using System; using System.Runtime.InteropServices;
public class Win {
  delegate bool One(IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(One f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint p);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr w, out Box r);
  public struct Box { public int L, T, R, B; }
  public static string Of(uint pid) { string s = ""; EnumWindows((w, l) => { uint p; GetWindowThreadProcessId(w, out p); Box r; if (p == pid && IsWindowVisible(w) && GetWindowRect(w, out r) && r.R - r.L > 300) s = (r.R - r.L) + "x" + (r.B - r.T); return true; }, IntPtr.Zero); return s; }
}
"@
function Look($exe) {
  Write-Host "--- $exe"
  if (!(Test-Path $exe)) { throw "It isn't there." }
  $p = Start-Process -FilePath $exe -PassThru; $null = $p.Handle; $size = ""
  foreach ($i in 1..30) { Start-Sleep -Milliseconds 500; if ($p.HasExited) { throw ("It ended with 0x{0:X8}." -f $p.ExitCode) }; $size = [Win]::Of($p.Id); if ($size -and $i -gt 8) { break } }
  if (!$size) { throw "It shows no window." }
  Write-Host "A window of $size, $([int]($p.WorkingSet64 / 1MB)) MB"; taskkill /T /F /PID $p.Id | Out-Null; Start-Sleep 1
}
$zip = Get-ChildItem "$from/*-windows-x64.zip" | Select-Object -First 1
Expand-Archive $zip.FullName look-zip -Force
Look (Get-ChildItem look-zip -Recurse -Filter terminalvibe-native.exe | Select-Object -First 1).FullName
$setup = Get-ChildItem "$from/*-setup.exe" | Select-Object -First 1; $to = Join-Path (Get-Location) "look-installed"
Start-Process -Wait -FilePath $setup.FullName -ArgumentList "/S", "/D=$to"
Look (Join-Path $to "terminalvibe-native.exe")
