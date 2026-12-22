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
$names = 'play', 'mods', 'runs', 'graphics', 'controls', 'language', 'tools', 'about'
for ($i = 1; $i -le 8; $i++) {
  $null = $ws.AppActivate($p.Id); Start-Sleep -Milliseconds 400
  [System.Windows.Forms.SendKeys]::SendWait("^$i"); Start-Sleep 3
  Shot "$i-$($names[$i-1])"
  $moving = Rest $p 5; Start-Sleep 25
  "$($names[$i-1]): $moving% just used, $(Rest $p 10)% of one core at rest"
}
$p.Refresh(); "memory: $([math]::Round($p.WorkingSet64/1MB)) MB, handles $($p.HandleCount), threads $($p.Threads.Count)"
foreach ($blur in 'as shipped', 'on') {
  if ($blur -eq 'on') {
    $null = $p.CloseMainWindow(); Start-Sleep 4; if (!$p.HasExited) { "still open"; $p.Kill(); Start-Sleep 1 }
    (Get-Content C:\Larp\launcher.ini) -replace '^motion_blur=.*', 'motion_blur=1' | Set-Content C:\Larp\launcher.ini
    $p = Start-Process C:\Larp\ViceLarp.exe -WorkingDirectory C:\Larp -PassThru; Start-Sleep 25
  }
  $null = $ws.AppActivate($p.Id); Start-Sleep -Milliseconds 400
  [System.Windows.Forms.SendKeys]::SendWait('^1'); Start-Sleep 2; [System.Windows.Forms.SendKeys]::SendWait('{F5}'); Start-Sleep 15
  Shot "play-pressed-$($blur -replace ' ', '-')"; Inis "blur $blur"
}
$p.Refresh(); if ($p.HasExited) { "closed by itself: $($p.ExitCode)" } else { $null = $p.CloseMainWindow(); Start-Sleep 4; "closes when asked: $($p.HasExited)"; if (!$p.HasExited) { $p.Kill() } }
Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error' } -ErrorAction SilentlyContinue | Where-Object Message -match 'ViceLarp|larp' | Select-Object -First 3 -ExpandProperty Message
Copy-Item C:\Larp\logs $out\logs -Recurse -ErrorAction SilentlyContinue; Copy-Item C:\Larp\launcher.ini $out -ErrorAction SilentlyContinue
exit 0
