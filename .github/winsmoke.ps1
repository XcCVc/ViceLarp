$ErrorActionPreference = 'Continue'
$out = 'C:\out'; New-Item -ItemType Directory -Force $out | Out-Null
$env:PATH = "$env:MESA_BIN;$env:PATH"; $env:GALLIUM_DRIVER = 'llvmpipe'
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { "resolution: $_" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$ws = New-Object -ComObject WScript.Shell
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $m = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($m); $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $m.Save("$out\$name.png"); $g.Dispose(); $m.Dispose()
}
function Rest($p, $secs) { $p.Refresh(); $a = $p.TotalProcessorTime.TotalSeconds; Start-Sleep $secs; $p.Refresh(); [math]::Round(($p.TotalProcessorTime.TotalSeconds - $a) * 100 / $secs, 1) }
function Inis($tag) { Get-ChildItem C:\Larp -Recurse -Include settings.ini, launcher.ini, controls.ini -ErrorAction SilentlyContinue | ForEach-Object { "--- $tag $($_.FullName)"; Select-String -Path $_.FullName -Pattern 'motion_blur|^\[|f10_synced|frame_rate|upscaler' | ForEach-Object { $_.Line } } }
New-Item -ItemType Directory -Force C:\Larp\game, C:\Larp\data\1A2B3C4D\saves\slots | Out-Null
Set-Content C:\Larp\game\game_scarlett_master.exe 'not a game'; Set-Content C:\Larp\game\MicrosoftGame.config 'x'
Set-Content C:\Larp\data\1A2B3C4D\saves\slots\a.sav 'made up'
Set-Content C:\Larp\data\1A2B3C4D\settings.ini "[picture]`nreflex = on"
Copy-Item .github\winsmoke.ini C:\Larp\launcher.ini
Set-Content C:\Larp\game-dir.txt 'C:\Larp\game'
[System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point 1900, 1060
$p = Start-Process C:\Larp\ViceLarp.exe -WorkingDirectory C:\Larp -PassThru
Start-Sleep 45
if ($p.HasExited) { "the launcher closed: $($p.ExitCode)"; Shot 'closed'; exit 1 }
"window: '$($p.MainWindowTitle)' $($p.MainWindowHandle)"
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class In {
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  public struct R { public int L, T, Rt, B; }
}
'@
$names = 'Play', 'Mods', 'Runs', 'Graphics', 'Controls', 'Language', 'Tools', 'About'
function Page { $p.Refresh(); ($p.MainWindowTitle -split ' - ')[0] }
function Until($want) { $t = [Diagnostics.Stopwatch]::StartNew(); while ($t.Elapsed.TotalSeconds -lt 6) { if ((Page) -eq $want) { return "$([int]$t.ElapsedMilliseconds) ms" }; Start-Sleep -Milliseconds 15 }; "MISSED (still $(Page))" }
$z = [UIntPtr]::Zero
$null = $ws.AppActivate($p.Id); Start-Sleep 2; "in front: $([In]::GetForegroundWindow() -eq $p.MainWindowHandle)"
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Cl { [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p); public struct P { public int X, Y; } }
'@
$o = New-Object Cl+P; $null = [Cl]::ClientToScreen($p.MainWindowHandle, [ref]$o); "in front, page at $($o.X),$($o.Y)"
function Click($x, $y) { $null = [In]::SetCursorPos($o.X + $x, $o.Y + $y); Start-Sleep -Milliseconds 150; [In]::mouse_event(2, 0, 0, 0, $z); Start-Sleep -Milliseconds 70; [In]::mouse_event(4, 0, 0, 0, $z) }
# The rows' middles in a window 1280 wide.
$rows = @(0, 91, 161, 199, 269, 307, 345, 415, 453)
foreach ($how in 'mouse', 'mouse after a rest') {
  foreach ($i in 3, 6, 2, 8, 4, 7, 5, 1) {
    if ($how -match 'rest') { Start-Sleep 14 } else { Start-Sleep -Milliseconds 900 }
    $t = [Diagnostics.Stopwatch]::StartNew(); Click 100 $rows[$i]
    "at $how -> $($names[$i-1]): $(Until $names[$i-1]), $([int]$t.ElapsedMilliseconds) ms with the press"
  }
}
function Kept($tag) { "at $tag, launcher.ini: $((Select-String C:\Larp\launcher.ini -Pattern '^motion_blur=').Line)" }
Kept 'first'
Click 100 269; Start-Sleep 2; Click 470 375; Start-Sleep 1; [System.Windows.Forms.SendKeys]::SendWait('blur'); Start-Sleep 3; Shot 'switch-before'
Click 1206 481; Start-Sleep 4; Shot 'switch-after'; Kept 'switched on with the mouse'
$null = $p.CloseMainWindow(); Start-Sleep 5; "closes when asked: $($p.HasExited)"; if (!$p.HasExited) { $p.Kill() }
Kept 'closed'
$p = Start-Process C:\Larp\ViceLarp.exe -WorkingDirectory C:\Larp -PassThru; Start-Sleep 25
Click 100 269; Start-Sleep 2; Click 470 375; Start-Sleep 1; [System.Windows.Forms.SendKeys]::SendWait('blur'); Start-Sleep 3; Shot 'switch-next-start'; Kept 'opened again'
Click 1206 481; Start-Sleep 4; Kept 'switched off with the mouse'
$null = $p.CloseMainWindow(); Start-Sleep 5; "closes when asked: $($p.HasExited)"; if (!$p.HasExited) { $p.Kill() }
exit 0
