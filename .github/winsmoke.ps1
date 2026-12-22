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
# What a slow run that did not crash leaves behind, with this PC's names in it.
New-Item -ItemType Directory -Force C:\Larp\logs | Out-Null
$me = $env:USERNAME
Set-Content C:\Larp\logs\play.log "INFO larp: game in C:\Users\$me\Games\x, on $env:COMPUTERNAME`n15.2 fps, 65.8 ms/frame (9.1 ms preparing; 61.0 ms on the GPU)"
Set-Content C:\Larp\logs\play.prev.log 'the run before'; Set-Content C:\Larp\logs\freezes.txt 'freeze=1'
Click 100 415; Start-Sleep 3
foreach ($k in @(0x11, 0x1D, 0), @(0x4B, 0x25, 0), @(0x4B, 0x25, 2), @(0x11, 0x1D, 2)) { [In]::keybd_event([byte]$k[0], [byte]$k[1], $k[2], $z); Start-Sleep -Milliseconds 60 }
Start-Sleep 2; [System.Windows.Forms.SendKeys]::SendWait('report'); Start-Sleep 2; Shot 'report-search'; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 5
Shot 'report-before'
Click 996 404; Start-Sleep 8
Shot 'report-after'
$found = Get-ChildItem "$env:USERPROFILE\Downloads", C:\Larp\logs -Filter 'problems-*.zip' -ErrorAction SilentlyContinue | Select-Object -First 1
if (!$found) { 'at report: NO ZIP'; exit 0 }
"at report: $($found.FullName -replace $me, '<me>'), $($found.Length) bytes"
Expand-Archive $found.FullName C:\rep
Get-ChildItem C:\rep -Recurse -File | ForEach-Object { "at report, in the zip: $($_.FullName.Substring(7)) $($_.Length) bytes" }
Get-Content C:\rep\logs\play.log | ForEach-Object { "at report, play.log says: $_" }
"at report, this PC's names left in it: $(@(Get-ChildItem C:\rep -Recurse -File | Select-String -SimpleMatch $me, $env:COMPUTERNAME).Count)"
$p.Refresh(); "still open: $(!$p.HasExited)"; $null = $p.CloseMainWindow(); Start-Sleep 5; "closes when asked: $($p.HasExited)"
exit 0
