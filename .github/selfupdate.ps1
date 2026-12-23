$want = 'df9a79dadcb4c613e7285d3d195b2d70d8bb4405'; $from = '320c545ee14e09433b1f5bae67314a343b10a5a6'
# The launcher of one build, left alone: it has to become the next one by itself.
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
function Build { ((Get-Content C:\Larp\build.txt | Select-String '^commit=').Line -replace '^commit=', '').Trim() }
New-Item -ItemType Directory -Force C:\Larp\game, C:\Larp\data\1A2B3C4D\saves\slots, C:\Larp\cache\made-up, C:\Larp\mods\Mine | Out-Null
Set-Content C:\Larp\game\game_scarlett_master.exe 'not a game'; Set-Content C:\Larp\game\MicrosoftGame.config 'x'
Set-Content C:\Larp\data\1A2B3C4D\saves\slots\a.sav 'made up'
Set-Content C:\Larp\data\1A2B3C4D\settings.ini "[picture]`nreflex = on"
Set-Content C:\Larp\cache\made-up\pipelines.bin 'made up shaders'; Set-Content C:\Larp\mods\Mine\mine.txt 'my own mod'
$ini = (Get-Content .github\winsmoke.ini) -replace '^whats_new_seen=.*', 'whats_new_seen=2026-12-24.1' -replace '^github_updates=.*', "github_updates=check`r`nupdate_channel=beta" -replace '^hdr=.*', "hdr=1`r`nmotion_blur=1" -replace '^even_pacing=.*', 'even_pacing=1' -replace '^font_size=.*', 'font_size=110' -replace '^frame_rate=.*', 'frame_rate=80' -replace '^skip_intro=.*', 'skip_intro=0'
Set-Content C:\Larp\launcher.ini $ini
Set-Content C:\Larp\game-dir.txt 'C:\Larp\game'
$mine = 'C:\Larp\data\1A2B3C4D\saves\slots\a.sav', 'C:\Larp\data\1A2B3C4D\settings.ini', 'C:\Larp\cache\made-up\pipelines.bin', 'C:\Larp\mods\Mine\mine.txt', 'C:\Larp\game\game_scarlett_master.exe'
$before = $mine | ForEach-Object { (Get-FileHash $_).Hash }
$keep = 'game_dir', 'frame_rate', 'upscaler', 'upscaler_scale', 'frame_generation', 'hdr', 'controls', 'motion_blur', 'mod_menu', 'even_pacing', 'font_size', 'skip_intro', 'display_mode', 'backup_saves'
$setBefore = $keep | ForEach-Object { (Select-String C:\Larp\launcher.ini -Pattern "^$_=" | Select-Object -First 1).Line }
"starts as $(Build)"; if ((Build) -ne $from) { 'not the build to start from'; exit 1 }
[System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point 1900, 1060
$p = Start-Process C:\Larp\ViceLarp.exe -WorkingDirectory C:\Larp -PassThru
$t = [Diagnostics.Stopwatch]::StartNew(); $done = $false; $i = 0
Start-Sleep 6; $null = $ws.AppActivate($p.Id)
while ($t.Elapsed.TotalSeconds -lt 300) {
  if ((Build) -eq $want) { $done = $true; "became $want after $([int]$t.Elapsed.TotalSeconds) s, nothing pressed"; break }
  if ($i % 5 -eq 0) { Shot "wait-$([int]$t.Elapsed.TotalSeconds)"; "$([int]$t.Elapsed.TotalSeconds) s: updates\ holds $((Get-ChildItem C:\Larp\updates -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name) $($_.Length)" }) -join ', ')" }
  $i++; Start-Sleep 2
}
if (!$done) { Shot 'never'; "NOT UPDATED: still $(Build)"; Get-Content C:\Larp\launcher.ini; Get-ChildItem C:\Larp\updates, C:\Larp\logs -ErrorAction SilentlyContinue; exit 1 }
Start-Sleep 25
$bad = 0
$new = Get-CimInstance Win32_Process -Filter "Name='ViceLarp.exe'"
"old launcher closed: $($p.HasExited)"; if (!$p.HasExited) { $bad++ }
"running now: $(@($new).Count): $($new.CommandLine)"
if (@($new).Count -ne 1 -or $new.CommandLine -notmatch '--updated' -or $new.ProcessId -eq $p.Id) { $bad++; 'NOT THE NEW LAUNCHER' }
Shot 'updated'
$after = $mine | ForEach-Object { (Get-FileHash $_).Hash }
"player files the same: $(($before -join ',') -eq ($after -join ','))"; if (($before -join ',') -ne ($after -join ',')) { $bad++ }
$setAfter = $keep | ForEach-Object { (Select-String C:\Larp\launcher.ini -Pattern "^$_=" | Select-Object -First 1).Line }
"settings now: $($setAfter -join '; ')"
"settings the same: $(($setBefore -join ';') -eq ($setAfter -join ';'))"; if (($setBefore -join ';') -ne ($setAfter -join ';')) { $bad++; $setBefore; '-- after'; $setAfter }
Select-String C:\Larp\launcher.ini -Pattern '^update_|^github_' | ForEach-Object { "launcher.ini: $($_.Line)" }
"left over: $((Get-ChildItem C:\Larp -Recurse -Filter '*.old-update' -ErrorAction SilentlyContinue).Count) old files, staging $(Test-Path C:\Larp\update-staging)"
# Every file of the new build is what its list says.
$wrong = 0; $n = 0
foreach ($line in Get-Content C:\Larp\manifest.sha256) { if ($line -match '^([0-9a-f]{64}) [ *](.+)$') { $n++; $f = Join-Path C:\Larp $Matches[2]; if (!(Test-Path -LiteralPath $f) -or (Get-FileHash -LiteralPath $f).Hash -ne $Matches[1]) { $wrong++; "WRONG: $($Matches[2])" } } }
"$n files of the new build checked, $wrong wrong"; if ($wrong -or !$n) { $bad++ }
# It rests: no second update of the same build.
$id = @($new)[0].ProcessId; Start-Sleep 45
$still = Get-Process -Id $id -ErrorAction SilentlyContinue; "the same launcher 45 s later: $($null -ne $still)"; if (!$still) { $bad++ }
Get-Process ViceLarp -ErrorAction SilentlyContinue | Stop-Process -Force
"problems: $bad"; exit $bad
