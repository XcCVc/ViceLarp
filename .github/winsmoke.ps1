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
foreach ($how in 'fast keys', 'human keys', 'human keys after a rest', 'mouse', 'mouse after a rest') {
  $r = New-Object In+R; $null = [In]::GetWindowRect($p.MainWindowHandle, [ref]$r)
  foreach ($i in 3, 6, 2, 8, 4, 7, 5, 1) {
    if ($how -match 'rest') { Start-Sleep 14 } else { Start-Sleep -Milliseconds 900 }
    if ($how -match 'mouse') {
      # The sidebar's rows, measured on the pictures at 100%.
      $y = @(0, 95, 131, 151, 187, 207, 226, 263, 282)[$i]
      $null = [In]::SetCursorPos($r.L + 90, $r.T + [int](($y - 31) * 1.29)); Start-Sleep -Milliseconds 120
      [In]::mouse_event(2, 0, 0, 0, $z); Start-Sleep -Milliseconds 70; [In]::mouse_event(4, 0, 0, 0, $z)
    } else {
      $hold = if ($how -eq 'fast keys') { 0 } else { 60 }
      [In]::keybd_event(0x11, 0x1D, 0, $z); Start-Sleep -Milliseconds $hold
      [In]::keybd_event([byte](0x30 + $i), [byte]($i + 1), 0, $z); Start-Sleep -Milliseconds $hold
      [In]::keybd_event([byte](0x30 + $i), [byte]($i + 1), 2, $z); Start-Sleep -Milliseconds $hold
      [In]::keybd_event(0x11, 0x1D, 2, $z)
    }
    "at $how -> $($names[$i-1]): $(Until $names[$i-1])"
  }
}
Shot 'end'
$null = $p.CloseMainWindow(); Start-Sleep 4; "closes when asked: $($p.HasExited)"; if (!$p.HasExited) { $p.Kill() }
exit 0
