ViceLarp - LarpCity V2 (AMD edition)
====================================

An unofficial build of LarpCity (github.com/larpcity/larp) with the RDNA 4
fixes of iceboerg00/larp-amd, graphics-fidelity fixes from Androtim/MiniXS,
an uncapped frame rate, faster starts and a launcher, ViceLarp.exe.
GPL-3.0-or-later. You need your own copy of the game.

Install
-------
1. Start from a working LarpCity "AMD FULL" package (the Larp\ folder that
   holds bin\, cache\, data\, controls.ini and the .bat launchers).
2. Copy everything from this download over it:
     ViceLarp.exe          -> Larp\ViceLarp.exe        (the launcher)
     bin\larp.exe          -> Larp\bin\larp.exe        (replace)
     bin\shader-replace\   -> Larp\bin\shader-replace\ (replace)
   Keep cache\ and data\: your shaders, saves and settings stay.
3. Start Larp\ViceLarp.exe (not as Administrator).

ViceLarp.exe is the launcher that was called LarpCity.exe: same settings,
same launcher.ini. The first time it starts it moves an old LarpCity.exe
beside it to LarpCity.exe.old, so the two never share launcher.ini; you can
delete that file. Photos still go to Pictures\LarpCity V2.

Updating
--------
ViceLarp updates by itself. When a newer build is out it downloads it,
checks it, puts it in once you have left the window alone for a few
seconds, and opens again. It never does that while you play, while shaders
are prepared or while anything else is under way, and only while its window
is in front. Each build is tried once; one that did not go in is offered on
a card instead. To choose for yourself: Tools -> Updates, "New builds on
GitHub".

ViceLarp looks for a newer build in two places, so none is missed:

- On GitHub. At every start, and once an hour while its window is open and
  the game is not running, it reads the newest build
  on github.com/XcCVc/ViceLarp-releases, a public page that holds only the
  build zips, their notes and their source: the files in its latest folder
  (and a GitHub release there, if one is newer). Its build.txt is read
  first, so a zip is only downloaded when it is newer than the build you
  run. It goes into the updates\ folder inside your Larp folder, through a
  .part file that is checked by size and against the build's
  SHA256SUMS.txt before it keeps its name, and once more before it goes in
  by itself. Tools -> Updates, "New builds on GitHub": "Update by itself"
  (the default), "Check and download new builds" (then you click Install),
  "Check, and ask before downloading" (it only says one is there), or "Off".
  "Check GitHub" checks now and downloads a newer build.
- On this PC. A ViceLarp zip in Downloads, on the Desktop or in the Larp
  folder. Those are offered on a card and never go in without your click.

"Go back" puts the build before this one back. The build you left does not
come in by itself again; the next one does.

Tools -> Updates shows this build, the newest zip found (where, commit,
date) and the newest build on GitHub. "Install update..." asks once
more ("Install <commit> now? This closes ViceLarp and restarts it"); click
again within 6 seconds. "Choose a zip..." installs a zip from anywhere.
It does nothing while the game or a shader prep runs. First every file is
checked against the zip's manifest.sha256 (CRC and SHA-256); then the files
that differ are unpacked into update-staging\ and swapped in, ViceLarp.exe
last, each old one kept as <name>.old-update until the next start. If one
file cannot be replaced, every file is put back and it says which and why;
if the PC stops mid-swap, the next start puts them back (update-state.txt).
A mod you turned off (.off) gets its update and stays off. Your cache\,
data\, saves, logs and settings are never in a package and never touched.
A zip from before the updater (without build.txt and manifest.sha256) is
copied over the folder by hand, once. Of the zips GitHub brought into
updates\, the newest two are kept; older ones the build you run is past
are removed. Zips anywhere else are never removed.
On the first start of a new build a card says what changed; a newer zip
(found or downloaded) shows its own changes in the same card, with Update
now. "Skip this build" also stops GitHub downloading that one.

Started it from another folder by mistake (an unzipped copy beside or
inside your Larp folder)? If that folder has no saves, ViceLarp.exe finds
the folder you played from and copies your saves, settings, controls,
compiled shaders and mods over by itself, once (moved-in.txt says from
where). It only copies: your old folder is never changed, and a save that
is already there is never replaced. Play waits until the shaders are in.
An update that does not change the shader translator compiles nothing
again: the cache is keyed on the translator itself, not on larp.exe.

First start
-----------
- Play page: Browse to the folder that holds game_scarlett_master.exe.
- Ready checks (the strip on Play): a green dot is fine; anything else
  says what to do. "Get it" fetches Microsoft's Direct3D 12 runtime (Agility SDK
  1.620.2) into bin\D3D12\ and AMD's FSR runtime (FidelityFX SDK 2.4.0)
  into bin\fsr\, each file checked against a pinned SHA-256.
- "Use recommended settings" picks the console by your card's memory
  (Series X from 16 GB, e.g. RX 9070 / 9070 XT), FSR for AMD cards and a
  frame cap that fits your display.
- Press PLAY. The launcher steps aside while you play and comes back when
  the game closes. If the game ends with an error, the logs are zipped into
  Larp\logs\ for a report (review the zip before you share it); the newest
  three of these zips are kept. If the last run did not close cleanly, Play
  first asks: Safe Mode (mods and frame generation off, windowed) or Normal
  start.

The launcher
------------
Eight pages in the sidebar; Ctrl and the page's number, or Ctrl+K and a
word, go there. On a wide window the settings pages stand in three parts:
the page's sections, its options, and a panel that shows what the page is
about and tells of the option you point at. A smaller window leaves out
the sections first, then the panel. "Show advanced options" at the foot of
a page brings back the rarely used rows; a row with a value of yours
always shows. The window moves only while you use it, then rests and draws
nothing.

With an Xbox controller: the D-pad or the left stick moves, A picks, B
goes back, LB and RB turn the page, Menu starts the game. It works while
the launcher is in front and no game runs. Nothing to set up.

Play: the state in large words, Play and Safe mode at the bottom left; a
strip along the foot with the ready checks (a green dot is fine; the one
to put right first is told, with its button; hold the mouse over any other
to read it); "Next start" at the right with the picture's path, the
profile, mods and controls. While Play waits for the shaders the words say so, with
Skip this time and Cancel. The game folder, the phone map and the rest
follow below.

Graphics: "Your picture's path" shows what the settings add up to: the
size the game draws, the size it is scaled to, the frames a second with
frame generation, and what your screen can show of them.

Controls: your keyboard and mouse, or your controller, drawn. With keys:
drag a word to another key, or click a key and press the new one. If that
key was taken, the two swap. F2, F5 to F11, [ and ] belong to ViceLarp's
own menus and are refused. Each change goes into controls.ini
at once, your other lines stay, and the file from before the first change
is kept as controls.ini.bak. Undo steps back; Default keys puts back
Classic PC. With a controller: its buttons light up as you press them, the
amber dot on a stick's dial is its dead zone and the dot on the line its
curve, both dragged, and Fix drift measures both sticks at rest. What each
pad button does is changed in the game's own Controller settings, not
here. (A PlayStation controller is drawn but does not light up.)

Mods: your mods, the ones ViceLarp checked and the online library as one
list with a search; the picked mod's facts, warnings and buttons stand
beside it. "Tested" is only on a mod that was run in the game.

Runs: your last eight runs at the left, the picked one at the right: its
figures against the run before it, its hitches over time, what changed
and what to try next.

New in this update
------------------
One shader recompile: the first start after this update compiles your
shaders again (the translator itself changed), so expect that run to
stutter while it does, as after a driver update. The launcher's Runs page
marks it "Compile run" so it is never compared against a normal one. Play
it to the end once; the next start finds everything cached.
The translator also does the same work faster (its author measured about
7% less time on a 103-shader set), so this recompile is a little shorter.

What the recompile brings, from LarpCity's main line (about 150 fixes since
the last merge): faster translated shaders (mesh shader lowering, fewer
instructions in the IR passes, loads of the same buffer merged), ray
tracing replacement shaders built with full optimisation, the sun shadow's
min/max mips no longer built one texel off (whole tiles of lit ground
shown shadowed), heap slots clamped again where a table list is read, and
16-bit conversions kept exact. The RX 9070 compiler-crash fix (a size
query's handle kept apart from its buffer's loads) is kept through all of
it.

Also new:
- F10 has film grain, lens flares, vignette, field of view and the
  weather fix as rows; keyboard driving applies at once; the long Display
  tab scrolls and keeps its place.
- DualSense triggers count as fully pressed at 95%, mouse buttons work on
  move keys, key presses are no longer lost in a hitch, Tab + Q opens the
  item wheel.
- Memory: when Windows memory runs low, V2 stops keeping extra compiled
  pipelines; that pause now ends again once the page file has grown, so
  a long session no longer stays in the low-memory mode. The ray tracing
  counters live in card memory instead of shared memory.
- play.log gets one line a minute on card memory and commit ("session
  watch"). If your fps drops after a long session, send that play.log: it
  shows what grew.
- The Runs page (Ctrl+3) compares any two of your last eight runs and has
  a Copy report button (see "Comparing runs" below).
- Frame generation pacing: at 2x the pacer now waits for, and moves by,
  the half-frame step its pictures are queued at (it used a third), and
  at 3x and 4x the pictures of a frame are evenly spaced again (the merge
  had bunched them, with a long gap before the next frame).
- Less CPU work a frame, from the newest upstream speed-ups: repeated
  barriers in one call are sent once, a host-copy refresh no longer scans
  every held range, table words take 4 bytes of scratch memory instead of
  256, and the audio convolution uses AVX2 where the CPU has it. None of
  them changes the shaders, so there is no extra recompile.
- AMD cards: the start no longer compiles every pipeline the game might
  draw just to keep it in AMD's shader cache (that overfilled the cache).
  Instead the pipelines the game usually needs next, the ones it creates
  right after ones you have drawn, are compiled in the background, so they
  no longer hitch at their first draw. The first session after this update
  fills the driver's cache with them; later sessions start from it.
- From the newest upstream (54 changes): a wait on the card now checks
  every second whether the card was lost and writes a warning while it
  waits, instead of waiting silently; mipmap trimming runs at most once a
  game frame; the in-game panels reuse their upload buffers instead of
  making new ones; play.log writes the memory account when the card goes
  over its memory budget; the input hooks read game memory through a
  checked reader; a game DLL's imports are only looked up in its own
  folder.
- Ray tracing: a ray now stops after 4095 candidate hits instead of
  running on far longer than on the console. On the AMD fork this hung the
  card every time a trauma kit was picked up, and two RX 9070 XT device
  removals had one of these shaders in flight. Only those 20 ray-tracing
  shaders compile again on the first start; the rest of your cache stays.
- From MiniXS: the game's screen dimming no longer starts while you play
  on a controller (pad input counts as activity), a freed address that
  is not one of V2's blocks is left alone, and a lost-card report names
  the command lists that were in flight.
- Ultra+ (F10 -> Upscaling -> Ultra+ preset): past what the console
  draws, through the game's own quality options: object, grass and
  texture detail twice as far, more cars in high detail, sharper textures
  up close, more screen-space reflection samples, sharper water
  reflections, and the sun's and local lights' shadows at ultra. Most of
  it takes effect at once, so flip it in game to compare. It costs frames
  and nothing about it was measured yet: run a benchmark on your card
  before keeping it. "Restore previous" puts back exactly the values you
  had; the Performance preset and Ultra+ share that one backup. Denser
  traffic and crowds are not in it: the game has no option for them that
  V2 can set.
- FSR 4 on RX 9000 cards: V2 already lets AMD's runtime pick the newest
  upscaler your card has, which is FSR 4 (machine learning) on RDNA 4. The
  Graphics page now says which version answered in your last run, read
  from logs\play.log; if an RX 9000 card ran FSR 3, it says what to update.
- Potato mode (Graphics page, top card): for a card with 4 GB of its own
  memory and a processor with few cores, smooth over sharp. Off by
  default, and turning it on takes two clicks: the switch first shows
  every setting it would change (from -> to), then "Apply potato mode"
  turns it on. It only ever lowers: Series S console profile, output
  1664 x 936, FSR at Performance (an upscaler you picked stays), a 30 fps
  cap with even frame pacing, frame generation off (it takes card memory),
  shader compilers sized by your processor and memory (Automatic, or Low
  if you had it), the one-run timing log off, and streamed textures two
  levels down (the game's LARP_TEXTURE_DETAIL; your own line in Advanced
  wins). Your values are kept in launcher.ini; turning it off is one click
  and puts them back, except one you changed since, which stays. No frame
  rate was measured on a 4 GB card: it is what lowers the load the most
  with the settings V2 has.
- Potato preset (F10 -> Upscaling -> Potato preset), the in-game half: the
  game's own sun and local-light shadows, soft and grass shadows,
  reflections, mirrors, water reflection size, screen-space samples and
  fog at low, grass detail at half distance, object detail at 0.75 (not
  lower, so nothing pops in close) and two cars in high detail. It never
  raises an option: one already at or below its value (yours or the
  game's own) stays. Restore previous puts back your values; it shares the
  one backup with the Performance preset and Ultra+.
- First start: a "Getting ready" card at the top of the Play page runs
  the steps that used to be separate, and shows each one live: finds the
  game on your drives, finds your saves, offers the performance profile
  that suits your card (only if you haven't picked any settings: Apply or
  Not now) and offers the missing Direct3D 12 runtime and AMD FSR files
  with their size, fetched on one click (the same SHA-256-pinned downloads
  as the Ready check, one try each; "Try again" if your connection drops).
  Nothing changes or downloads until you click. Then it says "Ready" with
  how long it took, and a Play button. It shows until the first game
  started from the launcher; "Hide" puts it away. A profile you applied is
  on the Graphics page, with Undo.
- Mod profiles (Play -> Mods): one click switches between Vanilla (every
  mod and the GG Engine menu off), Chaos (every mod on), Cinematic
  (Kerosene and GG Extras for photo mode, other mods off, upscaler at
  Quality) and Speedrun (mods off, intro skipped, 60 fps cap). "Save as
  profile" keeps your own mods and settings under a name. Before a profile
  replaces a setup no profile describes, that setup is kept as "My setup",
  so the way back is one click. Mods are switched by their .off name, as
  the Mod Manager does; nothing is deleted. Graphics settings a profile
  doesn't name stay as you set them.
- Save timeline (Tools -> Saves): besides the backup before every
  start, the launcher now backs up your saves while you play, each time
  the game has written a new save (once the files stop changing). Every
  backup is listed with its time and why it was made; Restore puts any of
  them back, after backing up the saves it replaces, so nothing is lost.
  The newest 40 are kept. Restore needs the game closed.
- Save finder: if copying the saves in stops partway, the notice now names
  the file it stopped at, says how many files were already copied, and
  where your previous saves were backed up, so you can put them back.
- Discord status (off by default): while the game runs, Discord can show
  "Playing on ViceLarp" with your card, frame rate and time played. It
  needs your own Discord Application ID once (Tools, "Show advanced
  options").
- Shaders card (Play page): prepares the shaders before you play after an
  update or a driver change, so the first start does not make them
  mid-game. Press Prepare after an update; with "Prepare automatically
  before Play" on (off by default), Play waits for it when needed ("Skip
  this time" starts at once). It also finds the caches of older
  installs and copies in only what this build can read. See "Preparing
  shaders" below.
- Hold my frame rate (experimental, off by default): Graphics page ->
  Frame rate, or F10 -> Display. When frames come slower than your cap
  for a second, it lowers one in-game detail option one step (screen-space
  samples, volumetrics, grass and object detail distance), and raises it
  back once there is room again; never above your own settings, and
  switching it off gives them back. The render size of DLSS/FSR is
  lowered only as a last resort, and only while the F10 menu is open or a
  load is on screen, because changing it rebuilds the game's render
  targets (a hitch). It is not true dynamic resolution: the game cannot
  change its render size every frame without its shaders being changed.
  Nothing of it was measured yet: how much it helps on your card is not
  known. play.log says each step ("frame-rate hold:"), and the run's
  frame-time line counts them.
- Photo mode (F9 > Photo, with GG Extras 1.2.0): freeze the world, fly a
  free camera, pick a filter, the time of day and the weather, and save
  photos without V2's panels to Pictures\LarpCity V2. Esc puts it all back.
- Benchmark: F9 > Benchmark > Run benchmark measures 60 seconds of your
  own driving (GG Extras adds a set start, clear noon and auto-drive) and
  writes logs\benchmark-<time>.txt.
- Tested mod: Meritline by SumoNoir (MIT), story achievements in an
  overlay (Ctrl+Shift+F8). The launcher downloads its author's release DLL,
  pinned by SHA-256, into mods\ with its licence in mods\Meritline\.
- Tested mod: nocrashcam by AzaelMew (GPL-3.0), no crash camera while in a
  vehicle. Built from its source; in extras\mods\, copy it into mods\.
- Autopilot: when a run crashes or runs slow, the Play page names the
  cause in plain words and offers one setting change for the next start,
  for example Series S after the card stopped responding on a Radeon,
  fewer shader compile threads after AMD's compiler crashed, or the shader
  cache set aside (renamed, never deleted) after a crash in the first run
  on a new driver. Nothing changes until you click Apply, and every change
  has Undo. If the same cause comes back, it offers the next change; when
  it has none left it says so. "Not now" is kept: that change is not
  offered again for that cause. Autopilot is off by default: turn it on
  under Tools -> Automatic help. Off, nothing is offered or changed. The card
  lists the last changes and, while Autopilot is on, has a switch to make
  them without asking (off, and it warns before it turns on).
- Arabic for V2's own menus and panels, read right to left, and a library
  of thirty fonts to draw V2's text in (see "Language and fonts" below).
- Your phone becomes the map (Play -> Phone map and resume, off by
  default): while the game runs, the Play page shows a link and a QR code.
  Open it on a phone on the same Wi-Fi for a live map with where you are,
  the waypoint and nearby markers; tap it to drop a waypoint pin in the
  game (on the game's map and radar; there is no route line to it). Only
  devices on your home network get an answer, and the link holds a new
  secret each run. With the switch off, nothing listens. The first time,
  Windows asks whether LarpCity may use the network: allow Private
  networks. Needs Kerosene and GG Extras.
- Offer to resume where I left off (same place, off by default): GG Extras
  keeps your spot, vehicle model, time and weather every ten seconds while
  you have no wanted level. At the next start, once you are in free roam,
  F9 -> Teleport asks "Yes, resume" or "No, start here". It never moves you
  on its own and reads or writes no save. It can't tell a mission from
  free roam: answer No during one.

Preparing shaders
-----------------
The Shaders card on the Play page says whether your cache is ready for
this build and your card's driver: Ready, Needs preparing (new version or
new driver), or Never prepared. Until you use the card it says Not checked
yet: nothing is checked, prepared or searched for, and Play starts the game
at once, as before. Check asks bin\larp.exe (it opens your card for a
moment). Prepare runs bin\larp.exe prep with your settings: it translates
every shader your earlier runs used (before your first run: every shader
in the game's files), then builds the pipelines your earlier runs made,
for the driver you have now. A bar shows each step and the time left at
the rate measured so far. Cancel stops it and keeps what was done (it can
take up to a minute to stop; after that it is ended). Closing the launcher
ends it too. The log is logs\prep.log.

With "Prepare automatically before Play" on (off by default), Play checks
first and prepares when needed. Skip this time starts the game at once
whenever Play is waiting, and turning the setting off lets Play go. A check
that gets no answer in 20 seconds lets Play go. If a prep fails, or ends
without everything written (a full disk), Play does not prepare that build
and driver again by itself; Prepare tries again, and a new build or driver
is prepared as usual. Nothing is prepared while the launcher copies an
older install's cache in.

Ready means every file was written: a prep that could not write some (a
full disk) says so, and the card does not say Ready.

What it can't make ahead of play (the card lists what was left):
- Before your first run there is no list of pipelines yet. A prep then
  makes the translations only and the card does not say Ready; the first
  run makes and lists the pipelines, and Prepare after it makes them all
  (Play does not prepare the same build and driver twice by itself).
- AMD cards: graphics pipelines no earlier run drew stay for their first
  draw, as at a start (they would crowd AMD's 3 GiB shader cache). Drawn
  and compute pipelines, and the ones usually needed next, are made.
- Pipelines whose shader the list does not store.

Older caches: Find older caches looks for larp caches elsewhere (the
default folder, folders your variables or settings name, cache\ beside
older installs, and the top two levels of each drive, for half a minute at
most; it runs only when you press it) and offers to import what
this build can read: translations made by the same translator, and
pipelines made for this card and driver. It only copies, and a file that
is already in your cache is kept. Translations with no record of what
made them (from before this update) can't be checked, so they are not
imported. Pipelines made for older drivers of this card can be deleted,
after you confirm, to free space.

Over 60 fps
-----------
Graphics page -> Frame-rate cap: 70 to 240, or Uncapped (70 and 80 are
for 2x frame generation on a 144 or 165 Hz screen: 140 and 160 fit it).
V2's frame clock follows the cap and the game is offered 120 Hz and your
display's refresh.
The game was made for 30/60: if physics or animation act up, go back to 60.
Frame generation on top puts generated pictures between the game's own.
AMD's FSR makes one to each (2x): 3x to 6x asked of FSR run as 2x, and
the menu row says so ("4x · FSR runs 2x"). For 3x to 6x on an AMD card,
set Frame generator to MVFG, V2's own generator (any card). Generated
pictures smooth motion; they do not lower input lag.

Your real numbers: every run's frame times are measured. When the game
closes, the launcher shows "Last run" on the Play page: average fps, the
99th-percentile frame time and the 1% low (plus about how many reach the
screen with frame generation). logs\play.log has the full line ("frame times
over the whole run": median, 95th / 99th / 99.9th, lows, long frames). For
graphs, Graphics page -> Frame-time log writes every frame to
logs\frametimes.csv.
Last run also says what held the frame rate, from how busy the graphics
card was: "graphics card at its limit" means a faster upscaler mode (FSR
Balanced -> Performance) or ray tracing off gives more fps; "the card had
room" means the frame-rate cap or the CPU side set the pace, so picture
settings would cost quality for nothing. A run that compiled many shaders
(the first after an update, or a new driver) says so: its stutters are the
compiles, which the next run finds cached.
To find what causes a stutter, Graphics page -> "Where frame time goes (one
run)" (or "Time the next run" on the Runs page): the next run writes the
card's time by kind of work (copies, streaming, frame generation, waits)
into logs\play.log, then the switch turns itself off. The Runs page shows
the heaviest kinds as bars, with a line on what each one is. It costs a few
fps while on, so use it to find stutter, not to measure fps; send play.log
(or Copy report) from that run.

Comparing runs: the launcher keeps your last eight runs on its Runs page
(Ctrl+3), each with its figures, how long you played, and the switches it
started with (the frame-rate cap, upscaler and frame generation, and F10
switches such as Submit ahead). Compare runs puts the latest beside the
run before it, or any kept run you pick: every figure with its change,
green when better (more fps, a higher 1% low, a lower 99th percentile) and
red when worse, and the switches that differ ("Submit ahead: off -> on").
A change under 1% is the usual wobble between two runs. It also says when
two runs are not a fair comparison: a run that compiled many shaders, a
"Where frame time goes" run, or a different frame-rate cap. For a fair A/B
test, change one switch at a time and play the same stretch for a few
minutes, after a first run has cached the shaders. Copy report puts the two
runs, the switches that differ and where the frame time goes on the
clipboard as plain text, to paste in a message when you ask for help.

What to try next: the first card on the Runs page reads the newest run's
own figures and says what to change, the smallest cost to the picture
first and one step at a time. After a compile run it only says to play
once more. When the card was at its limit it offers one step faster
render size (Balanced -> Performance, never Ultra performance) or frame
generation 2x, and names ray tracing as the costliest picture setting;
when the card had room it says the cap or the CPU side set the pace, so
picture settings would cost quality for nothing. Long frames (a 1% low
under half the average) get what the card was doing in the last timing
run, or a button to time one, and it says whether the change since the
run compared was faster, slower or within noise. A line that maps to a
launcher setting has a button that sets just that setting for the next
start.

Discord status (Tools page): Discord shows a status only for an app you
register, once: open discord.com/developers/applications, click New
Application, name it ViceLarp and create it, then copy its Application
ID (General Information) into the launcher. The ID is not a secret. To
show a picture beside the status, upload one named logo under Rich
Presence, Art Assets. While the game runs the launcher tells the Discord
app on your PC "Playing on ViceLarp", your card and the game's frame
rate (with frame generation, also what reaches the screen), and the time
played, at most every 15 seconds, and clears it when the game closes.
Nothing is sent when the ID is empty or the switch is off, and nothing
happens when Discord is not running. The frame rate comes from
logs\live.txt, which larp rewrites every 5 seconds while the game runs
and removes when it closes.

Smooth at speed (driving or flying fast): streamed textures are now
unpacked on a thread of V2's own instead of the game's, and the process
runs above normal priority (Windows' power throttling off), so a browser or
Discord busy in the background no longer slows the game's streaming. With
frame generation, only V2's pacer presents: the game never waits on a
generated picture's present, and pictures are timed to a fraction of a
millisecond (Windows' millisecond timers left 1-2 ms of jitter at 120 fps).
Compressed textures unpack about 1.6x faster on CPUs with AVX2 (every Ryzen
and every Intel Core since 2013), with byte-identical output, so your saved
texture store stays valid and nothing is unpacked again. The rest of the
streamed data (zlib) decompresses 1.2-1.7x faster too (libdeflate, same
bytes out), upload memory is prepared ahead on its own thread instead of
in the middle of a frame, and streaming memory the game gives back is kept
ready (up to 256 MB) instead of being returned to Windows and zeroed again
a moment later.

Less hitching while the city streams in (fast driving): the work of
bringing new textures onto the card no longer runs on the game's own
thread. Textures are made ahead on threads of their own, their copies are
recorded ahead and in parallel, and the game's thread no longer waits for
the texture lock. Upstream measured the game thread's texture time in the
heaviest moments falling from about 35 ms to about 5 ms a frame, and the
worst second of fps rising from 10.8 to 15.5 (an NVIDIA 6 GB laptop card;
not yet measured on AMD). Uploads also go to the card as they come
instead of all at once with the next frame, so the graphics card waits
less for them, and with frame generation 2x the game's frame and the next
generated one no longer land in the same screen refresh when the card is
the limit (upstream's hitch every half second). None of this changes
shaders: no recompile.

Fewer long freezes when new things appear (driving into a new area):
small copies of the game's buffers (1 MB or less) are now placed in big
memory blocks made ahead instead of each being created on its own, a call
into Windows' kernel on the game's thread every time. Upstream measured
the longest frame falling from 433 ms to 61 ms and the frames over 100 ms
from 25 to 0, with fps a little up (27.6 -> 28.9; an NVIDIA RTX 5070 Ti at
4K; not yet measured on AMD), for about 100 MB more video memory and
115 MB more RAM, nothing on a 16 GB card. Streaming changes are also kept
through a burst (the heap pass no longer falls back to redoing every slot
when the city streams in fast), and texture levels not yet on the card
are read from upload memory with AVX2 streaming loads. No recompile.

New optional switch: F10 -> Problems -> Smoothness -> Submit ahead (off
until you turn it on; takes effect at the next start). The game's draw
lists are sent to the card from a thread of their own, so the game's
thread starts its next frame sooner. Upstream measured about 2% more fps
and a quarter fewer frames over 35 ms where the CPU is the limit, and the
worst frame 94 -> 58 ms where the card is (NVIDIA, frame generation off;
not yet tried with frame generation or on AMD). Try a run with it on and
one off, and compare the two on the launcher's Runs page. Turning it, or
either AMD frame generation switch, on or off no longer makes the next
start re-check every pipeline. No recompile.

Faster shaders on AMD (one recompile): on Radeon cards under Windows, the
shader translator now drops buffer checks it can prove change nothing,
simplifies selects where only one side counts, and uses RDNA's own
max/min, median and fraction instructions where they give the same bits.
The fork these come from measured about +6% fps on an RX 9070 XT (4K,
FSR balanced). The first start after this update recompiles your shaders
once (the same wait as after a driver update); NVIDIA cards keep their
shaders and caches exactly as they were.

Farther detail: F10 -> Textures tab -> Object detail distance (1.5 or 2) now
sticks. Before, the game put it back to 1.0 at every start, so far
buildings kept the default detail whatever the menu said. Higher values
draw more of the city in full detail, at some GPU cost: try 1.5 first
and watch the fps panel.

Two optional switches in F10: Problems -> Pipeline wait (4 or 8 ms) stops
the hitch when a never-seen effect first appears, at the cost of that one
object missing for a frame; Frames -> Motion blur off (or a shorter blur
limit) keeps fast driving sharp, at no fps cost. None of this recompiles
shaders.

Two new AMD frame generation switches, both off until you turn them on
(F10 -> Frames -> Generation, Radeon cards only; each takes effect at the
next start):
- Frame generation on async compute: FSR's generated frame is made on a
  compute queue beside the game's next frame instead of ahead of it. The
  fork it comes from measured 5-8% more frames on an RX 9070 XT (4K, FG
  2x). Turn it off again if frame generation stutters or flickers.
- AMD frame generation swap chain: AMD's own swap chain shows and paces
  FSR's frames, the only way AMD's driver paces them (RX 9000, Adrenalin
  26.10.1 or later). It needs borderless or exclusive full screen, VSync
  off, and an fps inside your monitor's FreeSync range. If it fails, V2
  paces the frames itself and says so in play.log.
Try one at a time and compare the runs on the launcher's Runs page.

Motion blur is also a switch on the launcher's Graphics page, off until
you turn it on: at a high frame rate, and with generated frames, the
game's own blur only smears the picture. On is the game's own setting.
The launcher and F10 keep the same value; F10 alone has the blur's
strength and limit. One you had turned on in F10 stays on.

Ray tracing
-----------
V2 ray traces on cards with DXR tier 1.1 (RX 6000 and newer, RTX 20 and
newer). To turn it off: F10 -> Upscaling -> Ray tracing -> off, or F11 GG
Engine -> Visuals -> Ray tracing. It takes effect at the next start (the
menu says so), because ray tracing is set up once, when the game builds
its first scene. Off frees the card, but places lit by bounced light go
dark and the ray-traced shadows go; there is no stand-in lighting. To
only trim it: F10 -> Shadows has "Ray-traced distant lights" and
"Ray-traced moving shadows" (on/off) and "Ray-traced sun shadows" /
"Ray-traced local shadows" (down to Low), and F10 -> Quality has
"Ray-tracing structure quality". The GG Engine Home card shows whether
ray tracing is on and your card's DXR tier.

Language and fonts
------------------
V2's own text comes in English (the default), Arabic and the other
languages in the list: launcher -> Language page, or F10 ->
Display -> Language. The game's own subtitles use the game's languages;
Arabic covers V2's menus and panels (F10, the notices and the corner
panels), not the game's text. GG Engine (F11) and GG Mod (F9) keep their
English words.

In Arabic, letters are joined and lines run right to left, and F10's new
look is mirrored. The text is drawn in a font from Larp\fonts\: thirty
families with Arabic and Latin letters in four groups (Sans, Kufi, Naskh,
Display), under the SIL Open Font License (fonts\README.txt lists them).
Cairo is the default; the game loads only the family you pick. The
Language page shows one large example in the family you point at (or the
one picked), the names under it, and has, as F10 does: text size (90 to
150%), digits (Western or Arabic-Indic, shown for Arabic; names such as
F10 or DX12 keep theirs) and a dark edge around the letters. Under "More
text options": the edge's strength (Soft or Strong) and the letters'
weight (Regular or Bold; in F10 with "Show every option"). A font picked
is used in English too; with none picked, English keeps V2's own look.
The small FPS readout in the corner keeps its own look in every language.

GG Engine (F11)
---------------
Press F11 in game (or RB + d-pad up on a controller) for the GG Engine
menu: tabs of the settings that matter while playing (Home with a live FPS
graph, Visuals, Performance, Camera & driving, Controller, Overlay), pinned
Favorites (F / Y), and the Mods tab. Arrows or the d-pad move and change,
Space / X goes back to the default, Q E / LB RB switch tabs, Esc / B closes.
Every change is written at once and applies live, or at the next start when
the row says so. GG settings changes its colour, side, size and key.

GG Mod (F9)
-----------
Press F9 in game (or RB + d-pad down on a controller) for GG Mod, the game
mod menu: black glass lit violet to orange, separate from GG Engine. Its
pages (Player, Vehicle, Weapons, Teleport, World, Fun, Missions, Addons)
are filled by mods: with Kerosene and GG Extras (extras\GG-Extras.asi) in
Larp\mods\ you get god mode, never wanted, vehicle repair and power,
weapon sets, waypoint teleports, time, weather, traffic, gravity and more.
Quick holds the rows you pin (F / Y); Settings changes its key and look.
The performance panel moved to F2.

Mods: put a .dll or .asi in Larp\mods\ (this download has the folder, with
a README). The launcher's Mod Manager (Play page) lists every mod across
Larp\mods\, Larp\bin\mods\ and %LOCALAPPDATA%\larp\mods\, and turns each on
or off with a reversible rename. A DLL that exports gg_mod_init also gets
its own switches, sliders and buttons in the Mods tab -- see the gg-sdk\
folder (gg_engine.h, gg-engine.md, example_mod.c). The master Mod Menu
switch arms the GG Engine and the mod loader together; off loads neither.

Mod menu: the Mods card has "Get Kerosene". One click downloads Kerosene's
larp release from its GitHub page, checks it by SHA-256 (the release
LarpCity read before pinning it) and puts only ViceHook.dll, Kerosene.asi
and the Kerosene folder in Larp\mods\. A new Kerosene\settings.ini moves its
keys off LarpCity's: F3 opens the menu, Home clean mode, F4 ghost, End
noclip, F12 first person. Your own settings.ini is never replaced.
GG Extras (extras\GG-Extras.asi, "Add GG Extras" on the same card) adds
Addons > GG Extras to Kerosene: auto teleport to waypoint, blink forward,
sky drop, drop to ground, back to where you died, last vehicle, go back.
Rows marked EXP aren't checked in game yet; mission skip, mission unlock
and force save are marked N/A because the game has no native for them.
Mission Skipper (extras\MissionSkipper.asi, "Not tested" on the Mods page)
adds Addons > Mission Skipper to Kerosene: it marks a mission on offer as
completed through ViceHook, after copying and checking your saves
(data\<title>\mission-skip-backups). Not for a mission that is already
running: quit it first. Not checked in game yet. To go back to a copy, close
the game and run Restore-Mission-Skip-Backup.cmd in the Larp folder.
GG Police (extras\GG-Police.asi, "Not tested" on the Mods page) adds
F9 > Addons > Police. On duty, stop anyone on the street, or a driver
whose vehicle stands still: a line at the top of the screen says what the
next press does (Y, and N for something else; RB + D-pad right and RB + X
on a controller). Search them (the guns and cash they really carry), check
their ID, take the gun, arrest, lead them to your vehicle, hand them
over, or fine, warn and let go, each with an animation and a sound.
Handcuffs are a switch of their own that starts off: nobody has tried
them in this game build, and without them people keep their hands up.
Some run, a few draw a gun; a calm setting where nobody does. Also a
police vehicle through Kerosene's spawner, the police loadout with your
own weapons put back, and callouts. Nothing is on by default and On duty
starts off every time; turning it off undoes what duty changed. The
vehicle and loadout rows need the Kerosene in this zip. Not checked in
game yet. extras\GG-Police-README.md says what each part rests on.

Mod library: the Mods page (Ctrl+2, or "Browse mods" on the Mods card)
lists the mods for larp that people publish on GitHub. The launcher asks
GitHub's public search (no account, nothing about you, about three
minutes) and keeps the answer in modlib.tsv beside launcher.ini. It asks
only when you press Refresh: never at a start, and never just because you
opened the page. A list that is missing or a day old lights the Refresh
button. Search, pick a
category, sort by stars, last update or name, or show "Tested only". Each
mod has a sign. Tested: LarpCity V2 read and built it itself (hover the
sign for exactly what was checked); these install, switch on and off and
reinstall from the page. Not tested: LarpCity V2 has not checked it. Its
Download takes the file of its GitHub release into a quarantine folder,
looks at it without running it, and shows you what is in it; only after
you confirm does it go in, on trial, after a backup of your saves. Read
its code and releases before you run anything from it.

A mod file you downloaded yourself: "Add a mod file you downloaded..."
under the Mods page's head takes a .asi, .dll or .zip from your PC. A copy
goes into the quarantine folder and gets the same look and the same sheet
as a library download, then the same install on trial with its checkpoint;
your own file stays where it is. Its sign is always Not tested, and GitHub
is never asked about it. A program or installer (.exe, .msi, .bat, .ps1
and the like, or a 64-bit program renamed to look like a mod; a 32-bit
file is marked as one the game cannot load), a .7z or .rar (unpack it
yourself first), a DLL that only stands in for a Windows one
(dinput8.dll and the like), or a file already in a mods folder is refused
with the reason. A newer file of a mod you added (the same name without
its version) takes the place of the one before: the sheet says so, and
the old files go to mods-removed, not deleted. Nothing in it is run. To
undo, switch it off under Your mods.

Kerosene with LarpCity's fixes: this zip carries mods\Kerosene.asi, built
from Kerosene's own source (MIT) with LarpCity's fixes; copying the zip over
your Larp folder puts it in place of the release's (Menu Settings shows
v0.10.1-alpha+LarpCity.3). Get Kerosene keeps it and still brings
ViceHook.dll and the Kerosene folder. New: Weapons > Give Weapons > Give
Every Weapon puts every weapon the game accepts (the hidden ones too) in
your inventory with full ammo -- given, not shop-unlocked, and the wheel
still shows only what your body carries; Search Weapons; Kerosene\weapons.txt
is read; Weapon Tint (EXP, visual only). Attachments aren't possible (no
native). The Wardrobe already lists the whole clothing catalog; it gains
Search All Clothing and Random Look. Fixed: Infinite Ammo and Refill All
Ammo fill weapons they skipped (and say when the game took none); driving
with WASD no longer stops after opening the menu (its old F5 key flipped
larp's on-foot mode); Page Down teleports to the waypoint; Traffic and
Pedestrian Density "None" now hold; changing model warns before the phone
or shops break; the gun modes leave your own vehicle alone; Turn Everything
Off and Unload also switch off the weapon and vehicle options and Stay
Undressed; Indestructible and Top Speed Boost come off the cars you left.
New in LarpCity.3: a bridge GG Police and GG Extras use to spawn a vehicle
and give a loadout through Kerosene's own code; nothing changes in its menu.
Details: mods\Kerosene\LarpCity-fixes.txt.

Saves: before every start the launcher copies the game's saves into
save-backups\ beside them (newest 40 kept). Tools > Saves has
"Back up now", "Open backups" and the switch.

Finding your saves: when this Larp folder's data\ has no saves, the
launcher looks for them by itself on every fixed drive and in larp.exe's
own folder (%LOCALAPPDATA%\larp\data): a folder holding folders named like
5E1A2B3C with saves\ inside. It skips Windows, Program Files' system
folders, the recycle bin and hidden folders, and only reads. The Play page
then says "Hey, we found your saves" (where, which game, how many files,
when they were last saved) with "Use these saves", or "Hey, we couldn't
find your saves" with "Choose the folder myself" (the data folder, a
5E1A2B3C folder or its saves folder) and "Search again". "Use these saves"
backs up this folder's saves into save-backups\ first, then copies the
found ones in; the originals stay where they are and nothing is deleted.
"Not mine" hides a place for good (launcher.ini, [saves]). A search that
found nothing is not repeated by itself for a day; Tools > Saves >
"Find my saves" runs one whenever you like. With saves here, the launcher
only looks beside this folder, and offers newer saves it finds there.

The launcher's look: a dark window with one amber colour for what you can
press, the pages along the top (Ctrl+1 to Ctrl+8, or Tab to a page name and
the arrow keys), the last run in large figures with its change against the
run before in green or red, and thin bars to compare runs. It moves a little
when something changes (a page slides in, figures count up, a notice
unfolds) and draws nothing while nothing changes; while the game runs it
only keeps the play time going. Tools > Appearance > "Reduce motion" turns the
animations off. It is kept in launcher.ini ([launcher], reduce_motion) and
only changes the launcher's window, not the game.

Two looks: Glass (the default) has the pages in a sidebar at the left, large
page titles, settings in rounded grouped lists, and controls that lift a little
under the pointer and sink when pressed. Classic is the orange-on-black look
above, unchanged. Switch on Tools > Appearance > "Look": it changes
at once and stays on the same page. It is kept in launcher.ini ([launcher],
look=glass or look=classic) and only changes the launcher's window, not the
game.

Behind Glass's pages is a moving backdrop: a sky coloured by the time of day
like the Play picture, soft lights and an aurora, a far city and a lit grid
floor, all shifting a little with the pointer. It moves only while you use
the launcher's window (the pointer moves, a key, a page picked, the window
back in front) and rests a few seconds after; it stands still with Reduce
motion on or with Tools > Appearance > "Moving background" off (launcher.ini,
[launcher], moving_background). While the game runs its lights are out and
only its sky is drawn.

The old .bat launchers keep working: ViceLarp.exe writes game-dir.txt too.
In game: F11 GG Engine, F9 GG Mod, F10 settings, F2 overlay, F7 first person,
Alt+Enter fullscreen.

Credits
-------
LarpCity and its contributors; iceboerg00/larp-amd; Androtim/MiniXS
(github.com/Androtim/MiniXS, GPL-3.0-or-later); Kerosene by ACDevkit and
contributors (github.com/ACDevkit/Kerosene, MIT), its addon API by NaVAWU;
ViceHook (MIT); the NativeDB of ScriptHook VI (CC BY 4.0); VIctory and the projects
LarpCity credits. Not affiliated with or endorsed by the game's publisher,
AMD or NVIDIA.
