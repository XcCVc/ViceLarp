/*
 * GG Engine mod interface (LarpCity V2).
 *
 * A mod is a DLL in one of larp's mods folders (<larp>\mods, <larp>\bin\mods
 * or %LOCALAPPDATA%\larp\mods). When larp loads it, it calls the mod's
 *
 *     __declspec(dllexport) void gg_mod_init(const GgApi *api);
 *
 * if the mod exports one. A mod loaded some other way (an .asi through a
 * plugin host) can ask larp.exe for the table instead:
 *
 *     typedef const GgApi *(*GgGetApi)(void);
 *     GgGetApi get = (GgGetApi)GetProcAddress(GetModuleHandleW(NULL), "gg_get_api");
 *
 * Each control a mod adds is a row of the GG Engine menu's Mods tab (F11, or
 * RB + D-pad Up on a controller), or, after set_page (version 2), of a
 * page of the GG Mod menu (F9, or RB + D-pad Down): Player, Vehicle, Weapons,
 * Teleport, World, Fun, Missions, Photo or Benchmark (another name makes it
 * the Addons page's).
 * Its value is kept in larp's
 * menu_style.ini across runs, and the mod is called back with the kept value
 * once it is read. Callbacks run on a thread of larp's own ("gg-mods"), one
 * at a time, never on the game's threads and never under a lock of larp's:
 * a callback may call the table again. Strings are UTF-8, NUL-terminated,
 * copied by larp (at most 200 characters are kept).
 *
 * Later versions only add entries at the end. Check an entry is there
 * before calling it: GG_HAS(api, entry) (the table is long enough to hold
 * it). A mod built with this header then still runs on a larp with an
 * older table, without the newer entries.
 *
 * See docs/gg-engine.md.
 */
#ifndef GG_ENGINE_H
#define GG_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define GG_API_VERSION 5

/* Whether `api` (a const GgApi *) has `entry`: its size covers it. */
#define GG_HAS(api, entry) ((api)->size >= offsetof(GgApi, entry) + sizeof((api)->entry))

typedef void (*GgOnInt)(int32_t value, void *user);
typedef void (*GgOnFloat)(float value, void *user);
typedef void (*GgOnPress)(void *user);

typedef struct GgApi {
    uint32_t version;
    uint32_t size;

    /* Registers a mod; the same name again gives the same id. -1 on error. */
    int32_t (*register_mod)(const char *name, const char *version, const char *author, const char *about);

    /* Each add_* returns the control's id (-1 on error). Adding a control
     * with a label the mod already used gives the same control (its
     * callback replaced), so initialising twice is harmless. */

    /* A switch: on_change(0 or 1). */
    int32_t (*add_toggle)(int32_t mod, const char *label, const char *about, int32_t initial, GgOnInt on_change, void *user);
    /* A slider from min to max in steps of step (0: a hundredth of the range). */
    int32_t (*add_slider)(int32_t mod, const char *label, const char *about, float min, float max, float step, float initial,
                          GgOnFloat on_change, void *user);
    /* One of count (1 to 64) named choices: on_change(index). */
    int32_t (*add_choice)(int32_t mod, const char *label, const char *about, const char *const *choices, int32_t count,
                          int32_t initial, GgOnInt on_change, void *user);
    /* A button: on_press when pressed. */
    int32_t (*add_button)(int32_t mod, const char *label, const char *about, GgOnPress on_press, void *user);
    /* A read-out the mod updates with set_label (a speed, a count, a state). */
    int32_t (*add_label)(int32_t mod, const char *label, const char *text);
    int32_t (*set_label)(int32_t control, const char *text);

    /* A control's value (a toggle 0 or 1, a choice its index). */
    float (*get_value)(int32_t control);
    /* Sets a control's value from the mod (kept, shown; the mod is not called back). 1 if set. */
    int32_t (*set_value)(int32_t control, float value);

    /* A notice: in the menu, or at the top of the screen while it is closed. */
    void (*notify)(const char *text);
    /* Whether a GG menu is open, F11's or F9's (a mod may hold its own hotkeys meanwhile). */
    int32_t (*menu_open)(void);
    /* The frame rate as last measured (0 before the first). */
    float (*fps)(void);
    /* A line in larp's log, under the target gg_mod. */
    void (*log)(const char *text);

    /* Version 2. The GG Mod page (F9) the mod's next controls go on: "Player",
     * "Vehicle", "Weapons", "Teleport", "World", "Fun", "Missions" (any case),
     * another name for a page of its own under Addons, NULL or "" for the F11
     * Mods tab again. 1 if set. Check version >= 2 before calling it. */
    int32_t (*set_page)(int32_t mod, const char *page);

    /* Version 3 (check GG_HAS before calling each). */

    /* A benchmark: a window of `seconds` (5 to 600) of the game's frames from
     * the next frame presented on, measured by larp. When the frames counted
     * add up to `seconds`, larp writes logs\benchmark-YYYYMMDD-HHMMSS.txt (the
     * launcher's share card reads it); `scene` says what the run did, as
     * "auto-drive, clear, 12:00" or "manual drive". A countdown shows in the
     * top right corner meanwhile. 1 if started, 0 if one is running. */
    int32_t (*bench_begin)(float seconds, const char *scene);
    /* Ends the benchmark: 1 if its window had filled and the result is
     * written, 0 if it was cut short (an abort: nothing is written) or none
     * ran. Wait for bench_left to say 0 first: the window opens at the next
     * present and counts the game's frames, not the mod's clock. */
    int32_t (*bench_end)(void);
    /* The seconds left of the benchmark's window: above 0 while it waits for
     * its first frame or runs, 0 once it has filled (call bench_end now), -1
     * while none is asked for. */
    float (*bench_left)(void);
    /* A line in the countdown's corner, top right, such as a run's 3-2-1
     * before bench_begin ("Benchmark in 3, drive"); NULL or "" takes it away.
     * bench_begin takes it away too. */
    void (*bench_say)(const char *text);
    /* Hides (1) or shows again (0) larp's own panels: the performance panel,
     * the pipelines' progress, notices, a benchmark's countdown (a photo's
     * "Photo saved" still shows). A GG menu or the F10 menu opened by its key
     * still shows, so photo mode can be driven from it. */
    void (*overlay_hidden)(int32_t hidden);
    /* A photo of the next frame presented, as the player sees it but without
     * any of larp's panels, saved on a thread of its own to
     * Pictures\LarpCity V2\photo-YYYYMMDD-HHMMSS.png ("Photo saved" shows).
     * With frame generation on, that frame is presented plainly: the photo is
     * the game's own frame, never a generated one. 1 if asked, 0 if a photo is
     * waiting already. */
    int32_t (*photo)(void);
    /* A colour filter over the picture, drawn only while overlay_hidden is on
     * (photo mode): 0 none, 1 Warm, 2 Cool, 3 Noir (black and white), 4 Vivid,
     * 5 Film. Photos have it. Frame generation steps aside while one is drawn. */
    void (*photo_filter)(int32_t filter);
    /* Greys a control out when what it needs is missing (a native this game
     * build lacks): `reason` shows as its description, and a change of it is
     * refused with that reason. NULL or "" makes it usable again; adding the
     * control again does too. 1 if there is such a control. */
    int32_t (*set_disabled)(int32_t control, const char *reason);

    /* Version 4 (check GG_HAS before calling it). */

    /* A look assist for the mouse, for the next looks: the player's own turn
     * is multiplied by `scale` (0.25 to 1: slower near a target), and the
     * camera is turned once by `yaw` (to the left) and `pitch` (up) radians,
     * 0.03 at most each way per look, so the view never snaps. Turns asked
     * for before the camera took the last add up, within the same limit. Call
     * it every frame while it should last: 0.15 s after the last call it is
     * over. 1 if taken; 0, and nothing happens, while the mouse does not turn
     * the camera directly (a menu, the map, the weapon wheel, a controller, or
     * the mouse set to the right stick). Call it on the game's script thread
     * or any other. */
    int32_t (*look_assist)(float scale, float yaw, float pitch);

    /* Version 5 (check GG_HAS before calling it). */

    /* A prompt: two lines at the top of the screen while no menu is open, what
     * they are `about` (NULL or "": that line is left out) and what each of
     * two presses does, and the presses themselves. The `first` is key_first
     * (a virtual-key code, 0 for none) or RB + D-pad right on a controller,
     * the `second` (NULL or "": there is none) key_second or RB + X; the line
     * names the ones of the device used last. on_press is called
     * with 0 or 1, as every callback, and the game never gets the press.
     * Say it again while it should last, a few times a second: a second
     * after the last call it is over. NULL or "" as `first` takes it away at
     * once. There is one prompt: the last one said. 1 while it is there, 0
     * without one (or with the GG menus off).
     * It neither shows nor takes a press while the game is paused, in a shop's
     * menu or on its map, where larp can tell (game build 1.0.2.1, not under
     * LARP_CONTROLS=pad); larp can't tell the phone. A key that
     * plays the controller (LARP_CONTROLS=pad) stays the game's: the line
     * names the controller's press for it. */
    int32_t (*prompt)(const char *about, const char *first, const char *second, int32_t key_first, int32_t key_second,
                      GgOnInt on_press, void *user);
} GgApi;

#ifdef __cplusplus
}
#endif

#endif /* GG_ENGINE_H */
