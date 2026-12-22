# GG Engine

GG Engine is LarpCity V2's in-game menu and mod interface. It sits on top of
LarpCity's settings (the F10 menu) and its mod loader: it adds nothing to the
game's files and every row drives a setting larp already has.

It has two menus, each on its own key:

- **GG Engine** (**F11**): performance, visuals, the overlay and larp's own
  settings, plus mods' rows on its Mods tab.
- **GG Mod** (**F9**, or **RB + D-pad Down**): the game mod menu, with pages
  that mods fill (Player, Vehicle, Weapons, Teleport, World, Fun, Missions,
  Addons, Mods). See [GG Mod](#gg-mod-f9).

Opening one closes the other. The performance panel's key is **F2**.

Both are a side panel in the launcher's look: a column as tall as the screen,
against its right edge (or the left, or the middle: *Dock to*), about 28 % of
the screen's width, so the game stays in view beside it. Near black, the
launcher's amber as the one accent, hairlines between rows, page and section
names in spaced capitals. From top to bottom: the menu's name with the live
FPS and GPU load, the pages by name (the open one over a line of the
accent), the page's name and count, the rows, the description of the chosen
row, and the key hints.

## Opening it

| | Keyboard | Controller |
|---|---|---|
| Open / close | **F11** (or Insert, Home, F6: *GG settings → Open with*) | **RB + D-pad Up** (or L3 + R3, or off: *GG settings → Controller: open with*) |
| Move | ↑ ↓ | D-pad / left stick |
| Change | ← → (Enter steps forward) | D-pad ← →, A / Cross |
| Back to the default | Space | X / Square |
| Pin to Favorites | F | Y / Triangle |
| Tabs | Q / E, Tab, Page Up / Down | LB / RB (L1 / R1) |
| Close | Esc or the open key | B / Circle |
| Hand over to F10 | F10 | View + Menu |

The mouse works in both GG menus while one is open (the cursor is let go
then): the pointer lights the row or page name under it, a left click on a
page name opens that page, a left click on a row chooses it and presses it as
Enter does (a switch flips, a choice steps on, an action that asks asks
first), and the wheel moves the highlight a row a notch, stopping at either
end. A click beside the panel, or on a heading, does nothing. The keys and
the controller work as before.

Clicking both sticks (L3 + R3) is the game's Focus, so it no longer opens
the menu unless chosen in GG settings; a kept "on" from before reads as RB +
D-pad Up.

While the menu is open the game gets no input; the keys that closed it are
held back from the game until they are released. The open key never reaches
the game. F11 does nothing while the F10 menu is open (F10 may be waiting for
a key to bind); F10 pressed in GG Engine closes it and opens F10.

F11 is also the key of the analog trigger keys (for minigames that want a
trigger held part of the way, such as the safe drill: see
[controls-and-input.md](controls-and-input.md)). While GG Engine has F11, they
are turned on and off with the **Analog trigger keys** row on the
**Controller** tab instead; moving GG Engine to another key in GG settings
gives F11 back to them. They are off at every start either way.

## Tabs

| Tab | Rows |
|---|---|
| **Home** | Live frame rate with a 30-second sparkline, output size, upscaler and frame generation at a glance; frame rate, frame generation, upscaler, upscaler mode, graphics preset, first person, motion blur, the performance panel; F10 and restart. |
| **Visuals** | Gamma, exposure, sharpening, TAA, motion blur (and its limit and scale), texture detail, ray tracing (on/off, from the next start), graphics preset, HUD placement and scale, display mode, stretch. |
| **Performance** | Frame-rate cap, sync interval, frame generation and its generator / backend / FSR FG version / MFG unlocker, upscaler and mode, scaling mode, resolution, Reflex, Anti-Lag 2, swap buffers, pipeline wait, stream and card budgets, heap, console profile, host wave, released slots. |
| **Camera & driving** | First person, vehicle auto-centre, mouse sensitivity, invert Y, wheel invert, keyboard driving. |
| **Controller** | Controls (auto / keyboard and mouse / pad), prompts, DualSense lightbar, adaptive triggers and strength, haptics and gain; the analog trigger keys for minigames, on or off (see above). |
| **Overlay** | Performance panel size (F2), the panel at start, the corner panel (shown, corner, scale, opacity, colour, detail), the advisor, the F10 menu's style, text size, transparency and clock. |
| **Favorites** | Rows pinned from any tab. |
| **Mods** | Each registered mod with its controls, then every DLL larp loaded from the mods folders. |
| **GG settings** | Accent colour (Sunset, the launcher's amber and the default; Violet, Ocean, Lime, Gold, Crimson, Ice), animation (Smooth, Normal, Fast, Off), dock side (right, left, middle), size, glass opacity, FPS / GPU chips, key hints, change notices, the open key, the controller chord (RB + D-pad Up, L3 + R3 or off), reopening on the last tab and row, the start hint; clear favorites, reset these preferences. |

A row shows its state the way F10 does: greyed when the setting is not used
as things stand (or fixed by an environment variable), a **RESTART** badge
when a change waits for the next start. The box under the list says what the
chosen row does and whether a change applies **instantly** or at the **next
start**. Rows that do not exist on a machine (a start option hidden there) are
left out.

Changes are written to the same files F10 writes (`settings.ini`,
`menu_style.ini`, `controls.ini`), at once. The menu's own preferences and
favorites are kept as `gg_*` keys in `menu_style.ini`; with *Reopen on the
last tab* on, `gg_last` keeps the tab and row it was closed on (GG Mod's:
`ggmod_last`), written by the menu's painting thread when it closes there
for the first time, so the next start opens there too.

## How it is drawn

A thread of its own ("gg-engine") eases every moving part by the time that
passed (the panel sliding in from its edge, the rows following it, the
highlight, the line under the open page, switches, sliders, a changed value
ticking into place, notices; all at once with *Animation* off) and paints
the panel on the CPU: shapes by
signed distance, letters from GDI in Windows' own fonts (Segoe UI,
Bahnschrift, Segoe MDL2 Assets for the icons). Only a new picture is handed
to the overlay, which blends it over the frame at the next present; while
nothing moves, nothing is repainted (the FPS chip updates a few times a
second). The present never waits for the painting.

Where each part sits is one layout (`paint::Layout` in
`crates/larp-hle/src/gg/paint.rs`), worked out from the output's size and the
*Menu size* preference: the scale follows the output's height (1 at 1080
lines, at most 1.6), the width is 28 % of the output's between 440 and 640
reference pixels, and the list shows as many whole rows as fit (17 at the
default size with two lines of page names). Text that could leave its room
is cut with an ellipsis or wrapped.

## GG Mod (F9)

| | Keyboard | Controller |
|---|---|---|
| Open / close | **F9** (or Delete, F1: *Settings → Open with*) | **RB + D-pad Down** (*Settings* can turn it off) |
| Move, change, pages, back to default, pin to Quick, close | as in GG Engine | as in GG Engine |
| Search every page | **/**, then type; Backspace, Esc ends it | — |
| Hand over to F10 | F10 | View + Menu |

A search lists the rows of every page (Quick aside, each row once) whose
name holds each typed word, in any case: letters, digits and a space between
words. While it is on, Q, E, F and Space are letters; the arrows move and
change, Enter presses what it found, Esc (or B) ends it and leaves the menu
open on its page, as does a click on a page's name or closing the menu.

GG Mod is drawn by its own thread ("gg-mod") in the same way and the same
look as GG Engine, docked on the right by default. Its pages:

| Page | Rows |
|---|---|
| **Quick** | Rows pinned from any page (F / Y). |
| **Player**, **Vehicle**, **Weapons**, **Teleport**, **World**, **Fun**, **Missions**, **Photo**, **Benchmark** | The rows mods put there with `set_page`. With two or more mods on a page, each mod's rows sit under its name. Benchmark also has V2's own row: *Run benchmark (60 s, you drive)*, which needs no mod (a 3-2-1, then 60 seconds of your driving measured; the row again or Esc stops it, and a stopped run writes nothing). |
| **Addons** | Pages a mod named itself (any other name given to `set_page`), each under the mod's name. |
| **Mods** | The mod files in your mods folders, each with a switch (a warning sign and the trial's count for a mod the launcher has on record), and the mod files of the release's `extras\` that could be added. A loaded mod cannot leave a running game, so a press only notes the change in `mod-queue.ini` beside `launcher.ini`; the launcher makes it when the game has closed (at its start and when a run ends) and says what it did. A second press takes the change back. The folders are read when the page comes into view and after a press, on a thread of their own, never on a timer. |
| **Settings** | Open with, the controller chord, dock side (right, left, middle), size, glass opacity, animation, FPS / GPU chips, key hints, change notices, reopening on the last page and row, the start hint; open GG Engine, clear Quick, reset these preferences. |

A page no mod fills says how to fill it: GG Extras (the Kerosene addon in the
release zip's `extras\`, see [`mods/gg-extras`](../mods/gg-extras/README.md))
fills every page, and the launcher's **Get Kerosene** installs Kerosene for it.
The menu's own preferences and Quick are kept as `ggmod_*` keys in
`menu_style.ini`.

GG Mod takes ideas from what Menyoo-style menus offer. It is LarpCity's own
code: Menyoo's core is closed and its licence forbids repackaging it, so none
of it is used or shipped.

## Writing a mod

A mod is a DLL in one of larp's mods folders: `<Larp>\mods`,
`<Larp>\bin\mods` or `%LOCALAPPDATA%\larp\mods` (`LARP_NO_MODS=1` loads
none). If it exports `gg_mod_init`, larp calls it with the interface right
after loading it:

```c
#include "gg_engine.h"

static const GgApi *gg;

static void on_fov(float value, void *user) { /* apply it */ }

__declspec(dllexport) void gg_mod_init(const GgApi *api) {
    /* The entries of version 1; GG_HAS checks a later one before it is called. */
    if (!api || api->version < 1 || !GG_HAS(api, log)) return;
    gg = api;
    int32_t me = gg->register_mod("My mod", "1.0", "me", "What it does.");
    gg->add_slider(me, "Field of view", "Degrees.", 50.0f, 110.0f, 1.0f, 70.0f, on_fov, NULL);
}
```

A mod loaded another way (an `.asi` through a plugin host) gets the same
table from `gg_get_api`, which `larp.exe` exports:

```c
typedef const GgApi *(*GgGetApi)(void);
GgGetApi get = (GgGetApi)GetProcAddress(GetModuleHandleW(NULL), "gg_get_api");
const GgApi *gg = get ? get() : NULL;
```

| Entry | |
|---|---|
| `register_mod(name, version, author, about)` | The mod's id (the same name again gives the same id). |
| `add_toggle`, `add_slider`, `add_choice`, `add_button` | A row and its callback: on GG Engine's Mods tab, or on the GG Mod page set last. |
| `add_label`, `set_label` | A read-out the mod keeps up to date. |
| `get_value`, `set_value` | A control's value (set from the mod: kept and shown, no callback). |
| `notify(text)` | A notice: in the menu, or at the top of the screen while it is closed. |
| `menu_open()`, `fps()`, `log(text)` | Whether a GG menu (F11 or F9) is open, the measured frame rate, a line in larp's log. |
| `set_page(mod, page)` *(version 2)* | The GG Mod page the mod's next rows go on: `"Player"`, `"Vehicle"`, `"Weapons"`, `"Teleport"`, `"World"`, `"Fun"`, `"Missions"`, `"Photo"`, `"Benchmark"` (any case); another name makes a page of the mod's own under Addons; `NULL` or `""` puts the next rows back on the Mods tab. Adding a row the mod already has moves it to the current page. |
| `bench_begin(seconds, scene)` *(version 3)* | A benchmark window of 5 to 600 seconds of the game's frames, measured by larp from the next frame presented; when it fills, larp writes `logs\benchmark-YYYYMMDD-HHMMSS.txt` (game and shown frames, average and game fps, 1% low from the 99th percentile, longest frame, frames over 50 ms; the format the launcher's share card reads). `scene` says what the run did: `"auto-drive, clear, 12:00"` or `"manual drive"`. A countdown shows in the top right corner. 1 if started, 0 if one is running. |
| `bench_end()` *(version 3)* | Ends the window: 1 if it had filled and the result is written; 0 if it was cut short (an abort: nothing is written) or none ran. The window counts the game's frames from the next present, not the mod's clock: wait for `bench_left()` to say 0 first. |
| `bench_left()` *(version 3)* | The seconds left of the window: above 0 while it waits for its first frame or runs, 0 once it has filled (call `bench_end` now), -1 while none is asked for. |
| `bench_say(text)` *(version 3)* | A line in the countdown's corner, top right: a run's 3-2-1 before `bench_begin` (*Benchmark in 3, drive*). NULL or `""` takes it away; `bench_begin` does too. |
| `overlay_hidden(hidden)` *(version 3)* | 1 hides V2's own panels (the performance panel, the pipelines' progress, notices, a benchmark's countdown) for photo mode; 0 shows them again. A menu opened by its key (F9, F11, F10) still shows. |
| `photo()` *(version 3)* | A photo of the next frame presented, as the player sees it but with none of V2's panels, saved on a thread of its own to `Pictures\LarpCity V2\photo-YYYYMMDD-HHMMSS.png`; *Photo saved* shows. With frame generation on, that one frame is presented plainly, so the photo is the game's own frame and never a generated one. HDR is brought back to SDR: paper white just under white, brighter highlights rolled off. 1 if asked, 0 if a photo is waiting already. |
| `photo_filter(filter)` *(version 3)* | A colour filter over the picture, drawn only while `overlay_hidden` is on: 0 none, 1 Warm, 2 Cool, 3 Noir (black and white), 4 Vivid, 5 Film. Photos have it; frame generation steps aside while one is drawn. |
| `set_disabled(control, reason)` *(version 3)* | Greys a control out when what it needs is missing (a native the game build lacks), `reason` shown as its description; changing it is refused with that reason. NULL or `""` makes it usable again, and so does adding the control again. 1 if there is such a control. |
| `look_assist(scale, yaw, pitch)` *(version 4)* | A look assist for the mouse, for the next looks: the player's own turn times `scale` (0.25 to 1), and the camera turned once by `yaw` (left) and `pitch` (up) radians, 0.03 at most each way per look, so the view never snaps. Call it every frame while it should last; 0.15 s after the last call it is over. 1 if taken; 0, and nothing happens, while the mouse does not turn the camera directly (a menu, the map, the weapon wheel, a controller, the mouse set to the right stick). |
| `prompt(about, first, second, key_first, key_second, on_press, user)` *(version 5)* | Two lines at the top of the screen while no menu is open: what they are about, and what each of two presses does. The first press is the key `key_first` (a virtual-key code, 0 for none) or **RB + D-pad right**, the second `key_second` or **RB + X**; the line names the ones of the device used last. `on_press(0)` or `on_press(1)` says which was made, and the game never gets it. Say it again a few times a second while it should last: a second after the last call it is over, so a mod that stops leaves nothing. NULL or `""` as `first` takes it away at once. It neither shows nor takes a press while the game is paused, in a shop's menu or on its map, where larp can tell (game build 1.0.2.1, not under `LARP_CONTROLS=pad`); larp can't tell the phone. A key that plays the controller under `LARP_CONTROLS=pad` stays the game's, and the line names the controller's press instead. |

```c
if (gg->version >= 2) {
    gg->set_page(me, "Player");
    gg->add_toggle(me, "God mode", "No damage.", 0, on_god, NULL);
    gg->set_page(me, NULL);  /* back to GG Engine's Mods tab */
}
```

A mod whose rows are all on GG Mod pages shows one row on the Mods tab, *In
GG Mod (F9)*, with how many rows it has there. Version 1 and 2 mods keep
working unchanged: version 2 only adds `set_page` at the end of the table,
version 3 the eight entries after it, version 4 `look_assist`, version 5
`prompt`. Check an entry with `GG_HAS(api, entry)`
before calling it, so a mod built with the newer header still runs, without
them, on a larp with an older table:

```c
if (GG_HAS(gg, photo)) {
    gg->photo();
}
```

Values are kept in `menu_style.ini` as `gg_mod.<mod>.<label>`; when the
settings are read, a control whose kept value differs from its initial one
is set to it and the mod is called back with it. Callbacks run one at a time
on larp's "gg-mods" thread, never on the game's threads and never under a
lock of larp's, so a callback may call the interface again.

[`examples/gg_mod/example_mod.c`](../examples/gg_mod/example_mod.c) uses
every kind of control and builds with `cl /LD` or `clang -shared`.

GG Engine gives mods a menu, persistence and notices; what a mod does to the
game is its own. LarpCity's rule about game content and copyrighted assets
applies to mods shared from this repository too.
