// GG Police: a Kerosene addon made for LarpCity V2 (ViceLarp).
//
// Its rows are in larp's GG Mod menu, F9 > Addons > Police (GG Engine table, include/gg_engine.h, version 2 or later),
// and on duty the next step is in reach without it: a prompt at the top of the screen says what the next press does
// (version 5 of that table).
//   Duty        On duty (never kept on from the last run), and two things that only hold while on duty: no wanted
//               level, police ignore you. Clear wanted level.
//   Stops       anyone on foot, or a driver whose vehicle stands still: hands up; search, ID, take the gun, cuff, lead,
//               put in the vehicle, hand over; fine, warn, let go. Some run, some draw (the menu's shares).
//   Vehicle     a patrol vehicle through Kerosene's own spawner (Police Stanier, Buffalo, Granger, Bison 1800, Buzzard,
//               Lurepredator, Lowline), get in, repair, a police marker on it.
//   Loadout     the police set through Kerosene's own Loadouts path, and your own weapons put back the same way.
//   Callout     a suspect to find and stop.
// The vehicle and the loadout need the Kerosene that comes with ViceLarp (mods/kerosene-larpcity, patch 0003, the
// "LarpCity bridge"); with stock Kerosene those rows are greyed out with the reason and never called.
//
// The files: this one has the menu, duty, the vehicle, the loadout and the tick; police_stops.inl the people stopped;
// police_person.h what is made up about them and their weapons' names; police_sound.h the sounds; police_natives.h the
// natives, with who has called each one in this game build.
//
// Safety, as LarpCity's checklist for addons asks:
//   - nothing is on by default, and On duty starts off every time (a kept 1 is put back to 0);
//   - duty off undoes exactly what duty did: the wanted limit the game had, the police reaction, the map markers, the
//     people stopped, your own animation, the suspect; Kerosene's Turn Everything Off, F3's End Duty and unloading do
//     the same at once. (A gun taken, a fine paid and a person handed over are what you did, and stay so.);
//   - natives run only on Kerosene's tick (or its events), never on larp's "gg-mods" thread: the F9 callbacks only
//     store atomics; nothing here waits; nothing is allocated per frame;
//   - nothing new is done with no player, a dead player, a fade, a loading screen or a character switch, and a press
//     made then is dropped (not done later). Only undoing at once (Turn Everything Off, F3's End Duty, unloading) runs
//     then too: after an unload nobody would be left to do it;
//   - people are read from the game's own nearby list, guarded like Kerosene's scan (never GET_CLOSEST_PED or
//     GET_CLOSEST_VEHICLE, which fault while the world loads); a stop leaves players, animals, the dead, fellow officers,
//     story characters and anyone a story mission or scene owns (population type outside 1 to 5) alone;
//   - map markers are removed by the address of their cell, never by the bare id;
//   - every handle kept (the people stopped, the suspect, the vehicles, a marker) is checked again before each use;
//   - every native is looked up when GG Police starts: a row whose natives this game build lacks is greyed out with
//     the reason and never called. The handcuffs' three, which nobody has called in this game build, only run with the
//     Handcuffs row on, which starts off. They and those no one has seen work on a street's person here (their weapons
//     and cash) go through pn::Untried: one fault during the call, which Kerosene catches, and not again by this
//     copy (a reload's fresh one tries it again). (A native that only upsets the game later, on a thread of its own,
//     is past anyone's catching.)
// None of it has been checked in game yet: rows are marked EXP.
#define NOMINMAX
#include "kerosene_addon.h"
#include "gg_engine.h"
#include "gg_natives.h"
#include "keep_loaded.h"
#include "larp_bridge.h"
#include "weapon_notes.h"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <initializer_list>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#include "police_natives.h"
#include "police_person.h"
#include "police_sound.h"

using gg::Entity;
using gg::Vec3;
namespace n = gg::n;

namespace {
const KeroseneApiV1* g_api = nullptr;
// larp's GG Engine table (version 2 or later). Never cleared once found: larp keeps calling the rows' callbacks for as
// long as the game runs, and they use it.
const GgApi* g_gg = nullptr;
KeroLarpBridgeV1 g_bridge{};
bool g_haveBridge = false;
double g_clock = 0.0;    // seconds of play, added up from Kerosene's frame times (it holds each one to 0.1 s)

const char kNeedsBridge[] = "Needs the Kerosene that comes with ViceLarp";
const char kNeedsPrompt[] = "Needs a ViceLarp with GG API 5: use the rows below";
const char kFaulted[] = "It faulted in this game: off until the game restarts";
const char kStopped[] = "Not running in Kerosene: switch it on in F3 > Addons";
const char kNoNative[] = "Not in this game build (a native is missing)";
bool g_haveCore = false;  // the player, alive and in plain play can be asked: without it GG Police does nothing

// A notice in larp's own style, where the prompt is too (Kerosene's corner without larp's table).
void notify(const char* fmt, ...) {
    char buf[240];
    int at = snprintf(buf, sizeof buf, "Police: ");
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf + at, sizeof buf - size_t(at), fmt, ap);
    va_end(ap);
    if (g_gg) return g_gg->notify(buf);
    if (g_api) g_api->notify(g_api->context, buf);
}
void logf(const char* fmt, ...) {
    if (!g_api) return;
    char buf[240];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof buf, fmt, ap);
    va_end(ap);
    g_api->log(g_api->context, KEROSENE_LOG_INFO, buf);
}

// ---- the world ------------------------------------------------------------------------------------------------
Entity me() { return n::PLAYER_PED_ID(); }
bool exists(const Entity& e) { return e.valid() && n::DOES_ENTITY_EXIST(e); }
// A person GG Police holds or chases, checked again before each use: the handle may name someone (or something) else
// once the game has removed them, so it must still be a person who isn't a player and isn't dead.
bool isPerson(const Entity& e) {
    return exists(e) && n::IS_ENTITY_A_PED(e) && !n::IS_PED_A_PLAYER(e) && !n::IS_ENTITY_DEAD(e);
}
float dist2d(const Vec3& a, const Vec3& b) { return std::hypot(a.x - b.x, a.y - b.y); }
float distTo(const Entity& e, const Vec3& from) { return dist2d(n::GET_ENTITY_COORDS(e), from); }
// "north-east" and so on, from you towards (dx, dy) (+y is north), as GG Extras' phone pin says it.
const char* compass(double dx, double dy) {
    static const char* const names[] = {"north", "north-east", "east", "south-east", "south", "south-west", "west",
                                        "north-west"};
    double a = std::atan2(dx, dy) * 180.0 / 3.14159265358979 + 22.5;
    if (!std::isfinite(a)) return "near you";
    while (a < 0) a += 360.0;
    return names[int(a / 45.0) % 8];
}

// Memory the game says is there to read (its nearby-peds array is read in place, as Kerosene's scan reads it).
bool readable(uint64_t at, size_t len) {
    if (at < 0x10000 || at + len < at) return false;
    MEMORY_BASIC_INFORMATION mi;
    for (uint64_t q = at & ~uint64_t(0xFFF); q < at + len; q += 0x1000) {
        if (!VirtualQuery(reinterpret_cast<const void*>(q), &mi, sizeof mi) || mi.State != MEM_COMMIT ||
            (mi.Protect & (PAGE_GUARD | PAGE_NOACCESS)) || !(mi.Protect & 0xEE))
            return false;
    }
    return true;
}
constexpr int kNearbyMax = 64;  // read no further than this
constexpr uint64_t kNearbyReal = 512;  // a count over this is something else's memory
// The game's array of what is near `p` (`arr`, as its native gave it) into out (at most kNearbyMax); how many. One that
// can't be read is empty.
int readNearby(uint64_t arr, const Entity& p, Entity* out) {
    if (!readable(arr, 0x30)) return 0;
    const uint64_t* q = reinterpret_cast<const uint64_t*>(arr);
    uint64_t count = q[2];
    if (count > kNearbyReal) return 0;  // not the array (Kerosene's own limit): nothing in it is an entity
    if (count > uint64_t(kNearbyMax)) count = uint64_t(kNearbyMax);
    if (!count || !readable(arr + 0x28, size_t(count) * 16)) return 0;
    int k = 0;
    for (uint64_t i = 0; i < count; ++i) {
        Entity e;
        e.a = q[5 + i * 2];
        e.b = q[6 + i * 2];
        if (e.valid() && e != p) out[k++] = e;
    }
    return k;
}
int nearby(const Entity& p, Entity* out) {
    alignas(16) uint64_t buf[8] = {};
    n::GET_PED_NEARBY_PEDS(p, buf);
    return readNearby(buf[0], p, out);
}
int nearbyVehicles(const Entity& p, Entity* out) {
    alignas(16) uint64_t buf[8] = {};
    n::GET_PED_NEARBY_VEHICLES(p, buf);
    return readNearby(buf[0], p, out);
}

// Plain play: a player, alive, the screen faded in, no loading screen or character switch.
enum class Gate { Play, NoPlayer, Dead, Loading };
Gate gate(Entity* out) {
    const Entity p = me();
    if (!exists(p)) return Gate::NoPlayer;
    *out = p;
    if (n::IS_ENTITY_DEAD(p)) return Gate::Dead;
    if (!n::IS_SCREEN_FADED_IN() || n::GET_IS_LOADING_SCREEN_ACTIVE() || n::IS_PLAYER_SWITCH_IN_PROGRESS()) return Gate::Loading;
    return Gate::Play;
}

// Map markers, removed by the address of their cell (n::REMOVE_BLIP), and only when the game still has them.
const uint32_t kCopStyle = n::joaat("blip_style_cop_persistent");  // police blue
const uint32_t kSuspectStyle = n::joaat("blip_style_heat_vehicle");  // dark red
void removeBlip(int* blip) {
    if (*blip && n::DOES_BLIP_EXIST(*blip)) n::REMOVE_BLIP(blip);
    *blip = 0;
}

// A marker that follows someone: moved while the game has it, made again when it dropped it (never moved by a stale id).
void follow(int* blip, const Vec3& to) {
    if (*blip && n::DOES_BLIP_EXIST(*blip)) n::SET_BLIP_COORDS(*blip, to);
    else *blip = n::BLIP_ADD_FOR_COORDS(kSuspectStyle, to);
}

// ---- GG Mod (F9) ----------------------------------------------------------------------------------------------
// What you can do with a person. Those above kRowActs have a row; those below only the prompt.
enum Act : int {
    aStop, aSearch, aCheckId, aTakeGun, aArrest, aLead, aPutIn, aHandOver, aFine, aWarn, aLetGo, aOrderAway,
    kRowActs,
    aStay = kRowActs, aGetOut, aBreakOff,
    kActs
};
const char* const kActNames[kActs] = {"Stop them",         "Search them",  "Check their ID",         "Take the gun",
                                      "Cuff and arrest",   "Lead them",    "Put them in the vehicle", "Hand them over",
                                      "Write a fine",      "Warn and let go", "Let them go",          "Send them off",
                                      "Tell them to wait", "Get them out", "Break off"};
enum Flag : int { fDuty, fNoWanted, fIgnore, fCarBlip, fCuffs, kFlagCount };
enum Pick : int { pCar, pMelee, pPrompt, pKeys, pMood, kPickCount };
// A button of an act has the act's number; the others follow.
enum Cmd : int { cClearWanted = kRowActs, cSpawn, cGetIn, cRepair, cLoadout, cPutBack, cCallout, kCmdCount };
static_assert(kCmdCount <= 32, "one bit per button");

// The patrol vehicles: Kerosene's own rows of Vehicles > Police & Service (its data\vehicles.txt: model key and the
// setup column with the police presets), so the spawn is exactly the one its menu makes.
struct PatrolCar {
    const char* name;
    uint64_t key;
    const char* setup;
};
const PatrolCar kCars[] = {
    {"Police Stanier", 0xBF0A70C52349C98Full, "name=Police Stanier;presets=0x8BDE041C,0x2CA274DE,0x7F8AE636,0xD75192A7"},
    {"Police Buffalo", 0x006FB8715D528CAEull, "name=Police Buffalo;presets=0x845C4327,0x84F29776,0x6FCFC207"},
    {"Police Granger", 0x1226EFAFEE3CCE80ull, "name=Police Granger;presets=0xF6263CCA"},
    {"Police Bison 1800", 0x090032E09079F6FEull, "name=Police Bison 1800;presets=0x272B583F,0x916E4C03"},
    {"Police Buzzard", 0x964E35F77D2E6F77ull,
     "name=Police Buzzard;presets=0xFB5578D8,0xE1681937,0xA9D7B3AF,0xEDACB07B,0x5630C72C"},
    {"Police Lurepredator (boat)", 0x4788466D317AC90Cull, "name=Police Lurepredator (boat);presets=0x283E04D0"},
    {"Police Lowline", 0xE72C86983FEF4C16ull,
     "name=Police Lowline;presets=0x25A217E7,0xFEB8CA15,0xF8C7DE61,0xA8CE1EF9,0x8FAD92A8,0xAA183385"},
};
const char* const kCarNames[] = {"Stanier",          "Buffalo", "Granger SUV", "Bison pickup",
                                 "Buzzard (heli)",   "Lurepredator (boat)", "Lowline"};
// The police set, from Kerosene's weapon table: 2 long guns, 2 handguns and the melee weapon chosen.
const uint32_t kPoliceSet[] = {0xB4CEB6BDu /*Carbine Rifle*/, 0x2E40179Cu /*Girardi AZ1200*/, 0xC79AFBE5u /*Service Pistol*/,
                               0x5BCC9B46u /*Shocker Stun Gun*/};
const uint32_t kMelee[] = {0x304358EDu /*Baton*/, 0xEBA4BBDEu /*Flashlight*/};
const char* const kMeleeNames[] = {"Baton", "Flashlight"};
const char* const kPromptNames[] = {"Near or aimed at", "Aimed at only", "Off"};
struct PromptKeys {
    int first, second;  // virtual-key codes; the controller's two are larp's (RB + D-pad right, RB + X)
};
const PromptKeys kPromptKeys[] = {{'Y', 'N'}, {'U', 'O'}, {0, 0}};
const char* const kKeyNames[] = {"Y, other: N", "U, other: O", "Controller only"};
const char* const kMoodNames[] = {person::kMoods[0].name, person::kMoods[1].name, person::kMoods[2].name};
#define GGP_COUNT(a) int(sizeof(a) / sizeof((a)[0]))
constexpr int kSetSize = GGP_COUNT(kPoliceSet) + 1;  // the police set and the melee weapon
static_assert(GGP_COUNT(kCars) == GGP_COUNT(kCarNames) && kSetSize <= int(larpbridge::kMaxLoadout), "a name per vehicle; 8 at most");
static_assert(GGP_COUNT(kPromptKeys) == GGP_COUNT(kKeyNames) && GGP_COUNT(kMoodNames) == person::kMoodCount, "a name per choice");
const int kPickSize[kPickCount] = {GGP_COUNT(kCars), GGP_COUNT(kMelee), GGP_COUNT(kPromptNames), GGP_COUNT(kKeyNames), person::kMoodCount};
const int kPickFirst[kPickCount] = {0, 0, 0, 0, 1};  // what each choice starts as
constexpr float kFirstVolume = 60.f;

std::atomic<bool> g_live{false};        // GG Police is on in Kerosene: started, and not told to stop
std::atomic<uint64_t> g_tickAt{0};      // when Kerosene last ran it, in Windows' own milliseconds
std::atomic<bool> g_saidStopped{false};  // the rows say it isn't running: the next tick makes them usable again
std::atomic<bool> g_want[kFlagCount];   // the F9 switches, as larp last called back
std::atomic<int> g_pick[kPickCount];    // the F9 choices
std::atomic<uint32_t> g_cmds{0};        // F9 buttons pressed, not yet run
std::atomic<uint32_t> g_presses{0};     // the prompt's presses, not yet run: 1 what it says, 2 the other
std::atomic<bool> g_fixDutyRow{false};  // a kept "On duty" came back: show 0 again (the tick does it)
std::atomic<int32_t> g_dutyCtl{-1};     // the On duty row, for its callback on larp's thread
int32_t g_mod = -1, g_statusCtl = -1, g_lastCtl = -1;
std::atomic<int32_t> g_soundCtl{-1}, g_flagCtl[kFlagCount], g_pickCtl[kPickCount], g_cmdCtl[kCmdCount];  // the rows
// Why a row can't be used here (null: it can), found when GG Police starts: a native this game build lacks, or the
// bridge stock Kerosene doesn't have. Such a row is greyed out with the reason and never acted on.
const char* g_flagWhy[kFlagCount];
const char* g_pickWhy[kPickCount];
const char* g_cmdWhy[kCmdCount];
const char* g_soundWhy = nullptr;
bool g_canPrompt = false;  // larp's table has the prompt (version 5), and this game build can stop people

// What the tick has applied (Kerosene's fiber only).
bool g_duty = false, g_noWantedOn = false, g_ignoreOn = false;
int g_savedMax = -1;
double g_dutySince = 0.0, g_lastSlow = -1.0, g_lastLook = -1.0;
bool g_waiting = false;  // the last check found no plain play: the next one waits for the half-second step
Entity g_car;           // the patrol vehicle, as Kerosene's spawn event named it
uint64_t g_carKey = 0;  // its model: the handle is only trusted while it still names a vehicle of that model
int g_carBlip = 0;
uint64_t g_pendingKey = 0;  // a spawn asked for, not yet made
double g_pendingUntil = 0.0;
struct Callout {
    bool on = false, running = false;
    Entity suspect;
    uint64_t model = 0;
    int blip = 0;
    double until = 0.0;
    float dist = 0.f;
} g_call;
WeaponNotes g_notes;  // what each character carried before the police loadout
char g_status[128] = "Off duty";
char g_shown[128] = "", g_shownLast[160] = "";

constexpr double kPendingSecs = 20.0, kPendingBlocks = 6.0, kCalloutSecs = 180.0;
constexpr float kCalloutNear = 25.f, kCalloutFar = 60.f, kSuspectRuns = 15.f, kSuspectReach = 6.f, kSuspectGone = 250.f,
                kGetInReach = 50.f;

void* tag(int i) { return reinterpret_cast<void*>(intptr_t(i)); }
int untag(void* u) { return int(reinterpret_cast<intptr_t>(u)); }
int picked(int k) {
    const int v = g_pick[k].load();
    return v >= 0 && v < kPickSize[k] ? v : 0;
}

bool canGrey() { return g_gg && GG_HAS(g_gg, set_disabled) && g_gg->set_disabled; }
// A row that can't be used here is greyed out with why.
void grey(int32_t id, const char* why) {
    if (id >= 0 && why && canGrey()) g_gg->set_disabled(id, why);
}

// Whether Kerosene runs it. After three faults in half a minute Kerosene switches an addon off without a word to it:
// only the ticks stop. (So they do for a while when the game's scripts stand still: then the next one makes it right.)
constexpr uint64_t kNoTickMs = 3000;
bool running() { return g_live.load() && GetTickCount64() - g_tickAt.load() < kNoTickMs; }
template <typename F>
void eachRow(F&& f) {  // each row with why it can't be used, if it can't
    for (int i = 0; i < kFlagCount; ++i) f(g_flagCtl[i].load(), g_flagWhy[i]);
    for (int i = 0; i < kPickCount; ++i) f(g_pickCtl[i].load(), g_pickWhy[i]);
    for (int i = 0; i < kCmdCount; ++i) f(g_cmdCtl[i].load(), g_cmdWhy[i]);
    f(g_soundCtl.load(), g_soundWhy);
}
// larp's "gg-mods" thread: only atomics here (and larp's own table, which larp lets a callback use).
void offNotice() {
    if (!g_gg) return;
    eachRow([](int32_t id, const char*) { grey(id, kStopped); });
    g_saidStopped.store(true);
    g_gg->notify("GG Police isn't running: switched off in Kerosene (F3 > Addons), or the game stands still. On again, it undoes what it left");
}
void onGgFlag(int32_t v, void* u) {
    const int f = untag(u);
    if (f < 0 || f >= kFlagCount) return;
    const bool pressed = g_gg && g_gg->menu_open();  // (a value larp hands back comes with the menu closed)
    if (f == fDuty && v) {
        // Duty starts only from a press in the open menu, and only while the row shows it on: a value kept from the last
        // run that larp hands back (menu closed, or after GG Police put the row back to 0) is not a press.
        const int32_t ctl = g_dutyCtl.load();
        if (!running() || !pressed || ctl < 0 || g_gg->get_value(ctl) < 0.5f) {
            g_want[fDuty].store(false);
            g_fixDutyRow.store(true);
            if (!running() && pressed) offNotice();
            return;
        }
    }
    g_want[f].store(v != 0);
    if (!running() && pressed) offNotice();
}
void onGgPick(int32_t v, void* u) {
    const int k = untag(u);
    if (k >= 0 && k < kPickCount) g_pick[k].store(v);
}
void onGgButton(void* u) {
    const int c = untag(u);
    if (!running()) return offNotice();
    if (c >= 0 && c < kCmdCount) g_cmds.fetch_or(uint32_t(1) << c);
}

void onVolume(float v, void*) { sound::volume(int(std::lround(v))); }
void onPrompt(int32_t which, void*) {
    if (running() && (which == 0 || which == 1)) g_presses.fetch_or(uint32_t(1) << which);
}

bool carThere();                   // the patrol vehicle, asked again (below)
void endCallout(const char* why);  // (below)
void noteLeft();                   // what a fresh copy would have to undo, written down (below)
#include "police_stops.inl"

// The status line (F9's Duty row and F3's Duty info), sent to larp only when it changes.
void showStatus() {
    if (!g_duty) {
        snprintf(g_status, sizeof g_status, "Off duty");
    } else {
        Line l(g_status, sizeof g_status);
        l.add("On duty, %d min: ", int((g_clock - g_dutySince) / 60.0));
        scoreLine(&l);
        if (const int k = stopCount()) l.add(", %d stopped now", k);
        if (g_call.on) l.add(", suspect %.0f m", double(g_call.dist));
    }
    if (g_gg && g_statusCtl >= 0 && strcmp(g_status, g_shown) != 0) {
        g_gg->set_label(g_statusCtl, g_status);
        snprintf(g_shown, sizeof g_shown, "%s", g_status);
    }
    if (g_gg && g_lastCtl >= 0 && strcmp(g_lastStop, g_shownLast) != 0) {
        g_gg->set_label(g_lastCtl, g_lastStop);
        snprintf(g_shownLast, sizeof g_shownLast, "%s", g_lastStop);
    }
}

// ---- callouts -------------------------------------------------------------------------------------------------
bool suspectThere() { return stillThem(g_call.suspect, g_call.model); }  // still the one dispatch named
void endCallout(const char* why) {
    if (!g_call.on) return;
    removeBlip(&g_call.blip);
    // A suspect who ran was set to ignore other events: back to normal, unless they are stopped now.
    if (g_call.running && !stopOf(g_call.suspect) && suspectThere()) setHeld(g_call.suspect, false);
    g_call = Callout{};
    if (why) notify("callout %s", why);
}
void startCallout(const Entity& p) {
    if (g_call.on) return notify("you have a callout already (Let go ends it)");
    const Vec3 at = n::GET_ENTITY_COORDS(p);
    Entity list[kNearbyMax];
    const int k = nearby(p, list);
    for (int i = 0; i < k; ++i) {
        if (stopOf(list[i]) || cantStopOnFoot(list[i], p)) continue;
        const Vec3 s = n::GET_ENTITY_COORDS(list[i]);
        const float d = dist2d(s, at);
        if (d < kCalloutNear || d > kCalloutFar) continue;
        g_call.on = true;
        g_call.suspect = list[i];
        g_call.model = g_can.model ? n::GET_ENTITY_MODEL(list[i]) : 0;
        g_call.until = g_clock + kCalloutSecs;
        g_call.dist = d;
        g_call.blip = n::BLIP_ADD_FOR_COORDS(kSuspectStyle, s);
        return notify("dispatch reports a suspect on foot, %d m %s. Marked on your map: find and stop them", int(d),
                      compass(double(s.x) - at.x, double(s.y) - at.y));
    }
    notify("no one around for a callout. Try a busier street");
}

// ---- duty -----------------------------------------------------------------------------------------------------
// What duty has changed in the game and nobody has undone yet, kept where a fresh copy of this addon finds it: ViceHook's
// reload (Insert) and Kerosene's switching off a faulty addon take it away without kerosene_addon_shutdown, and the copy
// that starts next knows nothing of it. An environment variable of the game's process: gone with it, never on disk.
constexpr char kLeftName[] = "GG_POLICE_LEFT";
struct Left {
    struct One {
        uint64_t a = 0, b = 0, model = 0;
        int state = 0;  // 1 cuffed, 2 kept (Stop)
        bool there() const { return a || b; }
        bool operator==(const One& o) const { return a == o.a && b == o.b && model == o.model && state == o.state; }
    };
    // Room for a full set (the stops, the suspect, their markers and the vehicle's) of now and one of before a fault.
    static constexpr int kPeople = 2 * (kMaxStops + 1), kBlips = 2 * (kMaxStops + 2);
    int max = -1;  // the wanted limit before duty; -1: not changed
    int ignore = 0;   // police told to look away
    int posing = 0;   // your own animation
    One people[kPeople];
    int blips[kBlips] = {};

    void add(const One& o) {
        for (One& x : people)
            if (!x.there()) {
                x = o;
                return;
            }
    }
    void addBlip(int blip) {
        for (int& x : blips)
            if (blip && !x) {
                x = blip;
                return;
            }
    }
    void add(const Left& o) {
        if (max < 0) max = o.max;
        ignore |= o.ignore;
        posing |= o.posing;
        for (const One& x : o.people)
            if (x.there()) add(x);
        for (const int b : o.blips) addBlip(b);
    }
    bool operator==(const Left& o) const {
        return max == o.max && ignore == o.ignore && posing == o.posing && std::equal(people, people + kPeople, o.people) &&
               std::equal(blips, blips + kBlips, o.blips);
    }
    bool any() const { return !(*this == Left{}); }
    // "max ignore posing", the markers' "b<id>", the people's "p<reference>:<model>:<state>".
    static Left read() {
        char buf[1024] = "";
        Left l;
        const DWORD k = GetEnvironmentVariableA(kLeftName, buf, sizeof buf);
        int used = 0;
        if (!k || k >= sizeof buf || sscanf(buf, "%d %d %d%n", &l.max, &l.ignore, &l.posing, &used) != 3) return Left{};
        for (const char* at = buf + used; *at; at += used) {
            unsigned long long a, b, m;
            int v;
            if (sscanf(at, " b%d%n", &v, &used) == 1) l.addBlip(v);
            else if (sscanf(at, " p%llx:%llx:%llx:%d%n", &a, &b, &m, &v, &used) == 4) l.add(One{a, b, m, v});
            else break;
        }
        return l;
    }
    void write() const {
        char buf[1024];
        Line l(buf, sizeof buf);
        l.add("%d %d %d", max, ignore, posing);
        for (const int b : blips)
            if (b) l.add(" b%d", b);
        for (const One& o : people)
            if (o.there()) l.add(" p%llx:%llx:%llx:%d", (unsigned long long)o.a, (unsigned long long)o.b, (unsigned long long)o.model, o.state);
        SetEnvironmentVariableA(kLeftName, any() ? buf : nullptr);
    }
};
Left g_left;   // what an earlier copy, or this one before a fault, left behind: still to undo
Left g_noted;  // what is written there now
// The people stopped, the suspect and their markers.
Left leftOfPeople() {
    Left l;
    for (const Stop& s : g_stops) {
        if (s.any()) l.add(Left::One{s.who.a, s.who.b, s.model, int(s.cuffed) + 2 * int(s.kept)});
        l.addBlip(s.blip);
    }
    // (A suspect who runs was told to ignore other events, as one stopped.)
    if (g_call.on && g_call.running) l.add(Left::One{g_call.suspect.a, g_call.suspect.b, g_call.model, 0});
    if (g_call.on) l.addBlip(g_call.blip);
    return l;
}
void noteLeft() {  // around anything duty changes; written only when it differs
    Left now = leftOfPeople();
    if (g_noWantedOn) now.max = g_savedMax > 0 ? std::min(g_savedMax, 5) : 5;
    now.ignore = g_ignoreOn;
    now.posing = g_posing.valid();
    now.addBlip(g_carBlip);
    now.add(g_left);
    if (now == g_noted) return;
    now.write();
    g_noted = now;
}
// What g_left holds undone, as soon as there is a player to undo it for. Each thing is struck off, there and in the note,
// before it is touched: a fault on the way costs that one thing, and the next tick goes on with the rest.
void undoLeft(const Entity& p) {
    const auto strike = [](auto& at, auto none) {
        const auto was = at;
        at = none;
        noteLeft();
        return was;
    };
    if (const int max = strike(g_left.max, -1); max >= 0) {
        n::SET_DISABLE_PLAYER_WANTED_LEVEL(p, false);
        n::SET_MAX_WANTED_LEVEL(max > 0 ? std::min(max, 5) : 5);
    }
    if (strike(g_left.ignore, 0)) n::SET_POLICE_IGNORE_PLAYER(p, false);
    if (strike(g_left.posing, 0) && pn::IN_SCENARIO(p)) pn::END_SCENARIO(p);
    for (int& b : g_left.blips) {
        int blip = strike(b, 0);
        removeBlip(&blip);
    }
    for (Left::One& o : g_left.people) {
        if (!o.there()) continue;
        Stop s;  // let go as any other, if they are still who they were
        s.who.a = o.a;
        s.who.b = o.b;
        s.model = o.model;
        s.cuffed = (o.state & 1) != 0;
        s.kept = (o.state & 2) != 0;
        s.step = o.state ? Step::InCar : Step::Held;  // under arrest: out of a vehicle too, if they sit in one
        if (s.cuffed) {  // the cuffs on their own: a fault there must not cost the rest
            strike(o.state, o.state & ~1);
            if (s.kept ? sameOne(s.who, s.model) : there(s)) uncuff(s);
        }
        strike(o, Left::One{});
        letGo(s);
    }
}
// Take back what duty applied, now. Kerosene's fiber; works with no player too (the player's own settings then wait
// for nothing: the game makes them anew with the next player).
void undoDuty() {
    g_offer = Offer{};
    sayPrompt();
    sound::forget();
    g_pendingKey = 0;
    g_presses.store(0);
    if (!g_haveCore) {  // nothing was ever applied in a build without the player's natives
        g_noWantedOn = g_ignoreOn = g_duty = false;
        g_carBlip = 0;
        g_call = Callout{};
        endWork();
        for (Stop& s : g_stops) s = Stop{};
        return showStatus();
    }
    const Entity p = me();
    const bool player = exists(p);
    if (g_noWantedOn) {
        if (player) n::SET_DISABLE_PLAYER_WANTED_LEVEL(p, false);
        n::SET_MAX_WANTED_LEVEL(g_savedMax > 0 ? std::min(g_savedMax, 5) : 5);
        g_noWantedOn = false;
    }
    if (g_ignoreOn) {
        if (player) n::SET_POLICE_IGNORE_PLAYER(p, false);
        g_ignoreOn = false;
    }
    removeBlip(&g_carBlip);
    endCallout(nullptr);
    endWork();
    Entity you;
    if (g_posing.valid() && gate(&you) == Gate::Play) standUp(you);
    g_posing = Entity{};
    letAllGo();
    g_duty = false;
    noteLeft();
    showStatus();
}
// Duty off at once, its switch too: Turn Everything Off, F3's End Duty, unloading.
void dutyOffNow() {
    g_want[fDuty].store(false);
    if (g_gg && g_flagCtl[fDuty] >= 0) g_gg->set_value(g_flagCtl[fDuty], 0.f);
    if (g_duty || stopCount() || g_posing.valid() || g_call.on || g_carBlip) undoDuty();
}

// What the two duty switches ask for now: on duty, the switch on, and its natives in this game build.
bool wantNoWanted() { return g_duty && g_want[fNoWanted].load() && !g_flagWhy[fNoWanted]; }
bool wantIgnore() { return g_duty && g_want[fIgnore].load() && !g_flagWhy[fIgnore]; }
bool wantCarBlip() { return g_duty && g_want[fCarBlip].load() && !g_flagWhy[fCarBlip]; }
// Something duty must apply or undo right away (else it waits for the next half-second check).
bool dutyChanged() {
    const bool want = g_want[fDuty].load();
    if (want != g_duty) return true;
    return wantNoWanted() != g_noWantedOn || wantIgnore() != g_ignoreOn;
}

void syncDuty(const Entity& p) {
    const bool want = g_want[fDuty].load();
    if (want && !g_duty) {
        g_duty = true;
        g_dutySince = g_clock;
        g_lastSlow = g_lastLook = -1.0;
        g_score = Score{};
        sound::start();
        notify("on duty");
    } else if (!want && g_duty) {
        undoDuty();
        char shift[96];
        Line l(shift, sizeof shift);
        scoreLine(&l);
        notify("off duty, all undone. The shift: %s", shift);
    }
    const bool noWanted = wantNoWanted();
    if (noWanted != g_noWantedOn) {
        if (noWanted) {
            g_savedMax = n::GET_MAX_WANTED_LEVEL();
            g_noWantedOn = true;
            noteLeft();  // before it is done: a fault in the middle leaves nothing a fresh copy can't undo
            n::SET_MAX_WANTED_LEVEL(0);
            n::CLEAR_PLAYER_WANTED_LEVEL(p);
            n::SET_DISABLE_PLAYER_WANTED_LEVEL(p, true);
        } else {
            n::SET_DISABLE_PLAYER_WANTED_LEVEL(p, false);
            n::SET_MAX_WANTED_LEVEL(g_savedMax > 0 ? std::min(g_savedMax, 5) : 5);
        }
        g_noWantedOn = noWanted;
    }
    const bool ignore = wantIgnore();
    if (ignore != g_ignoreOn) {
        g_ignoreOn = g_ignoreOn || ignore;
        noteLeft();
        n::SET_POLICE_IGNORE_PLAYER(p, ignore);
        g_ignoreOn = ignore;
    }
    if (g_duty && g_status[0] == 'O' && g_status[1] == 'f') showStatus();
}

// ---- the patrol vehicle and the loadout (the bridge) ------------------------------------------------------------
bool needBridge() {
    if (g_haveBridge) return true;
    notify("%s", kNeedsBridge);
    return false;
}
bool needDuty() {
    if (g_duty) return true;
    notify("go on duty first (On duty)");
    return false;
}
const char* refused(int32_t r) {
    if (r == KEROSENE_QUEUE_FULL) return "Kerosene is busy, try again in a moment";
    if (r == KEROSENE_NOT_ACTIVE) return "Kerosene isn't ready for that now";
    return "Kerosene refused it";
}

void spawnPatrol() {
    if (!needBridge() || !needDuty()) return;
    // Kerosene may refuse the spot later without a word to us: the row is free again after a few seconds, while one
    // that takes its time still counts as the patrol vehicle when it comes.
    if (g_pendingKey && g_clock < g_pendingUntil - kPendingSecs + kPendingBlocks) return notify("still bringing your patrol vehicle");
    const PatrolCar& car = kCars[picked(pCar)];
    const int32_t r = g_bridge.spawn_vehicle(car.key, car.setup, car.name);
    if (r == KEROSENE_OK) {  // Kerosene tells you when it is there
        g_pendingKey = car.key;
        g_pendingUntil = g_clock + kPendingSecs;
        return;
    }
    g_pendingKey = 0;
    notify("%s", refused(r));
}
// The patrol vehicle, checked again before each use: still there, still a vehicle of the model Kerosene made, not
// wrecked. A handle that fails is forgotten (its marker too): the game may have given it to another vehicle.
bool carThere() {
    if (!g_car.valid()) return false;
    if (exists(g_car) && n::IS_ENTITY_A_VEHICLE(g_car) && n::GET_ENTITY_MODEL(g_car) == g_carKey && !n::IS_ENTITY_DEAD(g_car))
        return true;
    g_car = Entity{};
    g_carKey = 0;
    removeBlip(&g_carBlip);
    return false;
}
void getIn(const Entity& p) {
    if (!carThere()) return notify("no patrol vehicle: spawn one first");
    if (pn::IS_PED_IN_ANY_VEHICLE(p)) {  // not GET_VEHICLE_PED_IS_USING alone: it can name a car you just left
        return notify(n::GET_VEHICLE_PED_IS_USING(p, false) == g_car ? "you're in it" : "get out of this vehicle first");
    }
    if (distTo(g_car, n::GET_ENTITY_COORDS(p)) > kGetInReach) return notify("your patrol vehicle is more than 50 m away");
    for (int seat = -1; seat <= 2; ++seat) {
        if (!n::IS_VEHICLE_SEAT_FREE(g_car, seat)) continue;
        n::SET_PED_INTO_VEHICLE(p, g_car, seat);
        return;
    }
    notify("every seat is taken");
}
void repair() {
    if (!carThere()) return notify("no patrol vehicle: spawn one first");
    n::SET_VEHICLE_FIXED(g_car);
    n::SET_VEHICLE_ENGINE_HEALTH(g_car, 1000.f);
    n::SET_VEHICLE_BODY_HEALTH(g_car, 1000.f);
    n::SET_VEHICLE_PETROL_TANK_HEALTH(g_car, 1000.f);
    n::SET_VEHICLE_DIRT_LEVEL(g_car, 0.f);
    notify("patrol vehicle repaired");
}
void loadout(const Entity& p) {
    if (!needBridge() || !needDuty()) return;
    const uint64_t who = n::GET_ENTITY_MODEL(p);
    WeaponNotes::Note* note = g_notes.of(who);
    const bool tookNote = !note;
    if (tookNote) {  // what this character carries, once: Put back my weapons gives it back
        note = who ? g_notes.free() : nullptr;
        if (!note) return notify("can't note what you carry, so your weapons are left alone");
        uint32_t got = 0;
        const int32_t r = g_bridge.carried_weapons(note->w, larpbridge::kMaxLoadout, &got);
        if (r != KEROSENE_OK) return notify("%s", refused(r));
        note->n = std::min<uint32_t>(got, larpbridge::kMaxLoadout);
        note->who = who;
    }
    uint32_t set[kSetSize];
    for (int i = 0; i + 1 < kSetSize; ++i) set[i] = kPoliceSet[i];
    set[kSetSize - 1] = kMelee[picked(pMelee)];
    const int32_t r = g_bridge.apply_loadout(set, uint32_t(kSetSize), "Police");
    if (r != KEROSENE_OK) {
        if (tookNote) WeaponNotes::forget(note);  // nothing changed: nothing to put back
        return notify("%s", refused(r));
    }
}
void putBack(const Entity& p) {
    if (!needBridge()) return;
    WeaponNotes::Note* note = g_notes.of(n::GET_ENTITY_MODEL(p));
    if (!note) return notify(g_notes.any() ? "nothing to put back here: the weapons kept are another character's" : "nothing to put back");
    if (!note->n) {
        WeaponNotes::forget(note);
        return notify("you carried nothing before: nothing to put back");
    }
    const int32_t r = g_bridge.apply_loadout(note->w, note->n, "Your weapons");
    if (r != KEROSENE_OK) return notify("%s", refused(r));
    WeaponNotes::forget(note);
}
// Kerosene made a vehicle (its fiber, between frames): the one asked for is the patrol vehicle.
void KEROSENE_CALL onSpawned(void*, const KeroEventV1* e) {
    if (!e || e->type != KEROSENE_EVENT_ENTITY_SPAWNED || !e->data) return;
    const KeroEntitySpawnedV1* d = static_cast<const KeroEntitySpawnedV1*>(e->data);
    if (d->kind != KEROSENE_ENTITY_VEHICLE || !g_pendingKey || d->model != g_pendingKey || g_clock > g_pendingUntil) return;
    Entity car;
    car.a = d->entity[0];
    car.b = d->entity[1];
    if (!car.valid()) return;
    if (car != g_car) removeBlip(&g_carBlip);
    g_car = car;
    g_carKey = d->model;
    g_pendingKey = 0;
}

void button(int c, const Entity& p) {
    if (g_cmdWhy[c]) return notify("%s", g_cmdWhy[c]);  // greyed out: reached anyway (an older larp), still not done
    if (c < kRowActs) {
        if (c == aLetGo && !stopCount()) {  // works off duty too, and ends a callout
            if (g_call.on) return endCallout("ended");
            return notify("no one to let go");
        }
        if (c != aLetGo && !needDuty()) return;
        if (c == aStop) return stopRow(p);
        Stop* s = mine(n::GET_ENTITY_COORDS(p));
        if (!s) return notify("stop someone first");
        return doAct(Act(c), *s, p);
    }
    switch (c) {
    case cClearWanted: n::CLEAR_PLAYER_WANTED_LEVEL(p); return notify("wanted level cleared");
    case cSpawn: return spawnPatrol();
    case cGetIn: return getIn(p);
    case cRepair: return repair();
    case cLoadout: return loadout(p);
    case cPutBack: return putBack(p);
    case cCallout:
        if (needDuty()) startCallout(p);
        return;
    default: return;
    }
}

// Every half second while there is something to look after.
void halfSecond(const Entity& p) {
    const Vec3 at = n::GET_ENTITY_COORDS(p);
    if (g_duty) {
        if (g_noWantedOn) n::SET_MAX_WANTED_LEVEL(0);
        if (g_ignoreOn) n::SET_POLICE_IGNORE_PLAYER(p, true);
    }
    // The patrol vehicle: forgotten once it's gone (carThere); its marker only on duty, with the switch on.
    const bool mark = wantCarBlip() && carThere();
    if (mark && g_carBlip && n::DOES_BLIP_EXIST(g_carBlip)) n::SET_BLIP_COORDS(g_carBlip, n::GET_ENTITY_COORDS(g_car));
    else if (mark) g_carBlip = n::BLIP_ADD_FOR_COORDS(kCopStyle, n::GET_ENTITY_COORDS(g_car));
    else if (g_carBlip) removeBlip(&g_carBlip);
    stopsLook(p, at);
    // The callout: the marker follows the suspect, who runs once you come close.
    if (g_call.on) {
        if (!suspectThere()) {
            endCallout("over: the suspect is gone");
        } else {
            const Vec3 s = n::GET_ENTITY_COORDS(g_call.suspect);
            g_call.dist = dist2d(s, at);
            if (g_call.dist > kSuspectGone) {
                endCallout("over: the suspect got away");
            } else if (g_clock >= g_call.until) {
                endCallout("over: out of time");
            } else {
                follow(&g_call.blip, s);
                if (!g_call.running && g_call.dist < kSuspectRuns) {
                    g_call.running = true;
                    noteLeft();
                    setHeld(g_call.suspect, true);
                    pn::TASK_FLEE_PED(g_call.suspect, p);
                    notify("the suspect is running");
                }
            }
        }
    }
    showStatus();
}

// No wanted level on duty, every frame: the game resets these each frame (as GG Extras' and Kerosene's Never Wanted).
void holdNoWanted(const Entity& p) {
    n::CLEAR_PLAYER_WANTED_LEVEL(p);
    n::SET_DISABLE_PLAYER_WANTED_LEVEL(p, true);
}

// The last tick ended in a fault (Kerosene caught it). The native it was in, if it is one no one had seen work, is never
// called again, and its row says so. After any other the stops and the callout are over, so the same thing can't happen
// every frame, and what was done to those people is handed to undoLeft.
bool g_inTick = false;
void afterFault() {
    for (pn::Untried* u : kUntried) {
        if (!u->faulted()) continue;
        logf("%s faulted: not called again until GG Police is loaded anew", u->what);
        if (u->act >= 0) {
            g_cmdWhy[u->act] = kFaulted;
            grey(g_cmdCtl[u->act], kFaulted);
        }
        if (u == &g_cuff || u == &g_uncuff) {
            g_flagWhy[fCuffs] = kFaulted;
            grey(g_flagCtl[fCuffs], kFaulted);
        }
        return;
    }
    if (!g_inTick) return;
    logf("a fault in the last tick: the stops and the callout are over");
    g_left.add(leftOfPeople());
    endWork();
    for (Stop& s : g_stops) s = Stop{};
    g_call = Callout{};
    g_offer = Offer{};
}

void work(double dt, uint32_t cmds, uint32_t presses);
// Kerosene's tick (its UI fiber): everything that touches the game happens here. Off duty with no one stopped it is a
// few checks of its own state and no native. On duty the player and the game's state are read twice a second, who is
// around you for the prompt four times, or at once for a press or a switch changed; every frame only while someone has
// just been stopped or you are at work (and No wanted level's two natives).
void KEROSENE_CALL onTick(void*, double dt) {
    g_tickAt.store(GetTickCount64());
    if (std::isfinite(dt)) g_clock += std::min(std::max(dt, 0.0), 0.25);
    if (g_saidStopped.exchange(false) && canGrey())
        eachRow([](int32_t id, const char* why) {
            if (id >= 0) g_gg->set_disabled(id, why);  // usable again, or its own reason
        });
    if (!g_gg || g_mod < 0 || !g_live.load() || !g_haveCore) return;
    if (g_fixDutyRow.exchange(false) && g_flagCtl[fDuty] >= 0) g_gg->set_value(g_flagCtl[fDuty], 0.f);
    const uint32_t cmds = g_cmds.exchange(0), presses = g_presses.exchange(0);
    if (!cmds && !g_duty && !g_want[fDuty].load() && !stopCount() && !g_posing.valid() && !g_call.on && !g_carBlip && !g_left.any()) return;
    afterFault();
    g_inTick = true;
    work(dt, cmds, presses);
    g_inTick = false;
}
void work(double, uint32_t cmds, uint32_t presses) {
    const bool due = g_lastSlow < 0.0 || g_clock - g_lastSlow >= 0.5;
    const bool look = g_duty && g_canPrompt && (g_lastLook < 0.0 || g_clock - g_lastLook >= kLookEvery);
    if (!cmds && !presses && !due && (g_waiting || (!look && !stopsHurry() && !dutyChanged()))) {
        if (g_noWantedOn && !g_waiting) {  // not while the last check found no plain play
            const Entity p = me();
            if (exists(p)) holdNoWanted(p);
        }
        return;
    }
    Entity p;
    const Gate gt = gate(&p);
    if (gt != Gate::Play) {
        g_waiting = true;  // asked again at the next half-second check, not every frame
        g_lastSlow = g_clock;
        if (cmds) notify(gt == Gate::Dead ? "not while you're down" : "wait until you can play");  // dropped, not kept for later
        endWork();
        g_posing = Entity{};  // what you do after a scene, a fade or a loading screen isn't ours to end
        g_left.posing = 0;
        clearOffer();
        if (gt == Gate::Dead) {  // the callout ends and the people stopped go
            endCallout(g_call.on ? "over: you went down" : nullptr);
            letAllGo();
        }
        noteLeft();
        return;
    }
    g_waiting = false;
    if (g_left.any()) undoLeft(p);
    giveBack();
    syncDuty(p);
    if (g_duty && (presses & 1)) pressPrompt(false, p);
    else if (g_duty && (presses & 2)) pressPrompt(true, p);
    for (int c = 0; c < kCmdCount; ++c)
        if (cmds & (uint32_t(1) << c)) button(c, p);
    if (g_noWantedOn) holdNoWanted(p);
    stopsFrame(p);
    if (due) {
        g_lastSlow = g_clock;
        halfSecond(p);
    }
    if (g_duty && g_canPrompt && (look || cmds)) {
        g_lastLook = g_clock;
        refreshOffer(p);
    }
    noteLeft();
}

// ---- rows -----------------------------------------------------------------------------------------------------
const GgApi* findGg() {
    using GetApi = const GgApi* (*)();
    const FARPROC proc = GetProcAddress(GetModuleHandleW(nullptr), "gg_get_api");
    if (!proc) return nullptr;
    GetApi get = nullptr;
    memcpy(&get, &proc, sizeof get);
    const GgApi* t = get();
    if (!t || t->version < 2 || !GG_HAS(t, set_page) || !t->set_page) return nullptr;
    return t;
}

// What this game build and this Kerosene offer, found once when GG Police starts (Kerosene's fiber): each row gets
// the reason it can't be used, or none.
bool have(std::initializer_list<uint64_t> ids) {
    bool all = true;
    for (const uint64_t i : ids) {
        if (nativeExists(i)) continue;
        logf("native 0x%016llX is missing in this game build: the rows that need it are greyed out", (unsigned long long)i);
        all = false;
    }
    return all;
}
void checkNatives() {
    using namespace pn::id;
    g_haveCore = have({PLAYER_PED_ID, DOES_ENTITY_EXIST, IS_ENTITY_DEAD, GET_ENTITY_COORDS, IS_SCREEN_FADED_IN,
                       GET_IS_LOADING_SCREEN_ACTIVE, IS_PLAYER_SWITCH_IN_PROGRESS});
    const bool core = g_haveCore;
    const bool people = core && have({IS_ENTITY_A_PED, IS_PED_A_PLAYER, IS_PED_HUMAN, GET_ENTITY_POPULATION_TYPE, IS_PED_IN_ANY_VEHICLE,
                                      GET_PED_NEARBY_PEDS, SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, SET_PED_KEEP_TASK,
                                      CLEAR_PED_TASKS, GET_PERSCHAR_INDEX_FROM_PED_INDEX, GET_PERSCHAR_CHARACTER_HASH});
    const bool stops = people && have({TASK_HANDS_UP});
    const bool blips = have({BLIP_ADD_FOR_COORDS, DOES_BLIP_EXIST, SET_BLIP_COORDS, REMOVE_BLIP});
    const bool car = core && have({IS_ENTITY_A_VEHICLE, GET_ENTITY_MODEL});
    // What a stop does without where this game build lacks it (police_stops.inl).
    g_can.blips = blips;
    g_can.model = have({GET_ENTITY_MODEL});
    g_can.aim = have({GET_PLAYER_INDEX, GET_ENTITY_PLAYER_IS_FREE_AIMING_AT});
    g_can.male = have({IS_PED_MALE});
    g_can.cops = have({GET_PED_RELATIONSHIP_GROUP_HASH});
    g_can.combat = have({TASK_COMBAT_PED});
    g_can.flee = have({TASK_FLEE_PED});
    g_can.stand = have({TASK_STAND_STILL});
    g_can.pose = have({TASK_START_SCENARIO_IN_PLACE_HASH, IS_PED_USING_ANY_SCENARIO, PED_HAS_USE_SCENARIO_TASK});
    g_can.heading = have({SET_ENTITY_HEADING});
    g_can.footing = have({IS_ENTITY_IN_AIR, IS_PED_SWIMMING});
    g_can.drivers = car && have({TASK_LEAVE_ANY_VEHICLE, GET_VEHICLE_PED_IS_USING, GET_ENTITY_SPEED, GET_PED_IN_VEHICLE_SEAT,
                                 GET_PED_NEARBY_VEHICLES, IS_ENTITY_IN_AIR, IS_VEHICLE_SEAT_FREE, SET_PED_INTO_VEHICLE});
    g_can.lastVehicle = have({GET_PLAYERS_LAST_VEHICLE});
    const bool lead = have({TASK_FOLLOW_TO_OFFSET_OF_ENTITY, GET_ENTITY_SPEED});
    g_can.putIn = car && have({SET_PED_INTO_VEHICLE, IS_VEHICLE_SEAT_FREE, GET_PED_IN_VEHICLE_SEAT, TASK_LEAVE_ANY_VEHICLE});
    const auto offer = [&](pn::Untried& u, std::initializer_list<uint64_t> ids) { u.missing = !have(ids); };
    offer(g_cuff, {CUFF_PED, UNCUFF_PED});  // handcuffs that can't come off are never put on
    offer(g_uncuff, {CUFF_PED, UNCUFF_PED});
    offer(g_isCuffed, {IS_PED_CUFFED});
    offer(g_askArms, {HAS_PED_GOT_WEAPON, IS_WEAPON_VALID, GET_WEAPONTYPE_GROUP});
    offer(g_takeArms, {REMOVE_PED_WEAPONS_OF_TYPE});
    offer(g_askMoney, {GET_PED_MONEY});
    offer(g_setMoney, {SET_PED_MONEY});
    offer(g_custody, {SET_ENTITY_AS_MISSION_ENTITY, DELETE_PED, SET_ENTITY_AS_NO_LONGER_NEEDED});
    auto why = [](bool ok) -> const char* { return ok ? nullptr : kNoNative; };
    const char* bridged = !core ? kNoNative : g_haveBridge ? nullptr : kNeedsBridge;
    g_flagWhy[fDuty] = why(core);
    g_flagWhy[fNoWanted] =
        why(core && have({GET_MAX_WANTED_LEVEL, SET_MAX_WANTED_LEVEL, CLEAR_PLAYER_WANTED_LEVEL, SET_DISABLE_PLAYER_WANTED_LEVEL}));
    g_flagWhy[fIgnore] = why(core && have({SET_POLICE_IGNORE_PLAYER}));
    g_flagWhy[fCarBlip] = why(car && blips);
    g_pickWhy[pCar] = bridged;
    g_pickWhy[pMelee] = bridged;
    g_cmdWhy[cClearWanted] = why(core && have({CLEAR_PLAYER_WANTED_LEVEL}));
    g_cmdWhy[cSpawn] = bridged;
    g_cmdWhy[cGetIn] = why(car && have({IS_PED_IN_ANY_VEHICLE, GET_VEHICLE_PED_IS_USING, IS_VEHICLE_SEAT_FREE, SET_PED_INTO_VEHICLE}));
    g_cmdWhy[cRepair] = why(car && have({SET_VEHICLE_FIXED, SET_VEHICLE_ENGINE_HEALTH, SET_VEHICLE_BODY_HEALTH,
                                         SET_VEHICLE_PETROL_TANK_HEALTH, SET_VEHICLE_DIRT_LEVEL}));
    const char* weapons = bridged ? bridged : why(have({GET_ENTITY_MODEL}));  // whose weapons they are
    g_cmdWhy[cLoadout] = weapons;
    g_cmdWhy[cPutBack] = weapons;
    for (const int a : {aStop, aSearch, aCheckId, aArrest, aFine, aWarn}) g_cmdWhy[a] = why(stops);
    g_cmdWhy[aLetGo] = why(people);
    const auto untried = [&](const pn::Untried& u) { return !stops || u.missing ? kNoNative : u.bad ? kFaulted : nullptr; };
    g_flagWhy[fCuffs] = untried(g_cuff) ? untried(g_cuff) : untried(g_uncuff);
    g_cmdWhy[aTakeGun] = untried(g_askArms) ? untried(g_askArms) : untried(g_takeArms);
    g_cmdWhy[aLead] = why(stops && lead);
    g_cmdWhy[aPutIn] = why(stops && g_can.putIn);
    g_cmdWhy[aHandOver] = untried(g_custody);
    g_cmdWhy[aOrderAway] = why(stops && g_can.flee);
    g_cmdWhy[cCallout] = why(stops && g_can.flee && blips);
    // The prompt: larp's table has it, and there is someone to stop.
    g_canPrompt = stops && g_gg && GG_HAS(g_gg, prompt) && g_gg->prompt;
    g_pickWhy[pPrompt] = g_pickWhy[pKeys] = !stops ? kNoNative : g_canPrompt ? nullptr : kNeedsPrompt;
    g_pickWhy[pMood] = why(stops);
    g_soundWhy = why(stops);
}

// An older larp that can't grey a row out gets no row at all.
bool rowShown(const char* why) { return !why || canGrey(); }
void flagRow(int f, const char* label, const char* about) {
    g_flagCtl[f] = -1;
    if (!rowShown(g_flagWhy[f])) return;
    g_flagCtl[f] = g_gg->add_toggle(g_mod, label, about, 0, onGgFlag, tag(f));
    if (f == fDuty) g_dutyCtl.store(g_flagCtl[f]);
    if (g_flagCtl[f] < 0) return;
    grey(g_flagCtl[f], g_flagWhy[f]);
    const bool kept = g_gg->get_value(g_flagCtl[f]) >= 0.5f;
    if (f == fDuty) {  // never on at the start
        g_want[f].store(false);
        if (kept) g_gg->set_value(g_flagCtl[f], 0.f);
    } else {
        g_want[f].store(kept);
    }
}
void pickRow(int k, const char* label, const char* about, const char* const* names) {
    g_pickCtl[k] = -1;
    if (!rowShown(g_pickWhy[k])) return;
    g_pickCtl[k] = g_gg->add_choice(g_mod, label, about, names, kPickSize[k], kPickFirst[k], onGgPick, tag(k));
    if (g_pickCtl[k] >= 0) g_pick[k].store(int(std::lround(g_gg->get_value(g_pickCtl[k]))));
    grey(g_pickCtl[k], g_pickWhy[k]);
}
void buttonRow(int c, const char* label, const char* about) {
    g_cmdCtl[c] = -1;
    if (!rowShown(g_cmdWhy[c])) return;
    g_cmdCtl[c] = g_gg->add_button(g_mod, label, about, onGgButton, tag(c));
    grey(g_cmdCtl[c], g_cmdWhy[c]);
}

void soundRow() {
    sound::volume(int(kFirstVolume));
    g_soundCtl = -1;
    if (!rowShown(g_soundWhy)) return;
    g_soundCtl = g_gg->add_slider(g_mod, "Sound volume", "The mod's own tones and radio clicks. 0: none.", 0.f, 100.f, 10.f, kFirstVolume,
                                  onVolume, nullptr);
    if (g_soundCtl >= 0) sound::volume(int(std::lround(g_gg->get_value(g_soundCtl))));
    grey(g_soundCtl, g_soundWhy);
}

void ggRegister() {
    if (!g_gg) {
        logf("no GG Mod (F9) here (larp.exe without GG Engine version 2): GG Police has nothing to show");
        return;
    }
    for (int f = 0; f < kFlagCount; ++f) {
        g_want[f].store(false);
        g_flagCtl[f] = -1;
    }
    for (auto& c : g_cmdCtl) c = -1;
    for (int k = 0; k < kPickCount; ++k) {
        g_pick[k].store(kPickFirst[k]);
        g_pickCtl[k] = -1;
    }
    g_cmds.store(0);
    g_presses.store(0);
    g_fixDutyRow.store(false);
    g_dutyCtl.store(-1);
    g_mod = g_gg->register_mod("GG Police", "2.0.0", "LarpCity",
                               "Go on duty: stop and search anyone, ID, arrests, patrol vehicle, callouts. Off by default.");
    if (g_mod < 0) return;
    g_tickAt.store(GetTickCount64());
    g_saidStopped.store(false);
    g_live.store(true);  // before the rows: larp may call a row back as soon as it is added
    g_gg->set_page(g_mod, "Police");
    g_statusCtl = g_gg->add_label(g_mod, "Duty", "Off duty");
    snprintf(g_shown, sizeof g_shown, "Off duty");
    g_lastCtl = g_gg->add_label(g_mod, "Last stop", g_lastStop);
    snprintf(g_shownLast, sizeof g_shownLast, "%s", g_lastStop);
    flagRow(fDuty, "On duty", "Starts off each time. Off undoes what duty changed.");
    pickRow(pPrompt, "Prompt", "On duty: who the next press is about. Top of the screen.", kPromptNames);
    pickRow(pKeys, "Prompt keys", "On a controller: RB + D-pad right, other: RB + X.", kKeyNames);
    pickRow(pMood, "How people react", "Draw: of those who really carry a gun.", kMoodNames);
    soundRow();
    buttonRow(aStop, "Stop", "EXP: who you aim at, or the nearest. Again: a shout.");
    buttonRow(aSearch, "Search", "EXP: 4 s beside them. Guns and cash are their real ones.");
    buttonRow(aCheckId, "Check ID", "EXP: 3 s. Clean, or wanted: then arrest them.");
    buttonRow(aTakeGun, "Take the gun", "EXP: after a search. Really taken off them.");
    buttonRow(aArrest, "Cuff and arrest", "EXP: they stay, hands up, until you lead them.");
    flagRow(fCuffs, "Handcuffs", "Never tried in this game build. Off: hands up instead.");
    buttonRow(aLead, "Lead them", "EXP: they walk with you. Again: they wait.");
    buttonRow(aPutIn, "Put in the vehicle", "EXP: yours, within 8 m. Again: they get out.");
    buttonRow(aHandOver, "Hand over", "EXP: into custody. They leave the street.");
    buttonRow(aFine, "Fine", "EXP: from the cash they carry, then they go.");
    buttonRow(aWarn, "Warn", "EXP: a word, then they go.");
    buttonRow(aLetGo, "Let go", "Undoes the stop. With no one stopped: ends a callout.");
    buttonRow(aOrderAway, "Send off", "EXP: let go, and they run off.");
    buttonRow(cCallout, "Request a callout", "EXP: a suspect nearby to find and stop.");
    flagRow(fNoWanted, "No wanted level on duty", "EXP: stars stay at 0 while on duty.");
    flagRow(fIgnore, "Police ignore you on duty", "EXP: other officers leave you alone on duty.");
    buttonRow(cClearWanted, "Clear wanted level", "EXP: drops the stars you have now.");
    pickRow(pCar, "Patrol vehicle", "What Spawn patrol vehicle brings.", kCarNames);
    buttonRow(cSpawn, "Spawn patrol vehicle", "EXP: Kerosene's own spawner, police version.");
    buttonRow(cGetIn, "Get in patrol vehicle", "EXP: driver's seat if free, within 50 m.");
    buttonRow(cRepair, "Repair patrol vehicle", "EXP: the last one you spawned here.");
    flagRow(fCarBlip, "Patrol vehicle on map", "EXP: a police marker on it while on duty.");
    pickRow(pMelee, "Melee weapon", "The one the police loadout gives.", kMeleeNames);
    buttonRow(cLoadout, "Police loadout", "EXP: carbine, AZ1200, pistol, stun gun, melee.");
    buttonRow(cPutBack, "Put back my weapons", "Gives back what you carried before the loadout.");
    g_gg->set_page(g_mod, nullptr);
    logf("GG Mod (F9) > Addons > Police ready (%s)", g_haveBridge ? "with the LarpCity bridge" : "stock Kerosene: no bridge");
}

// Kerosene's Turn Everything Off.
void KEROSENE_CALL onEffectsOff(void*, const KeroEventV1*) { dutyOffNow(); }
void KEROSENE_CALL onEndDuty(void*) {
    const bool was = g_duty;
    dutyOffNow();
    if (g_api) g_api->notify(g_api->context, was ? "Police: off duty" : "Police: you weren't on duty");
}
void KEROSENE_CALL infoDuty(void*, char* out, uint32_t cap) { snprintf(out, cap, "%s", g_status); }
}  // namespace

extern "C" {
KEROSENE_EXPORT int32_t KEROSENE_CALL kerosene_addon_info(KeroseneAddonInfoV1* out) {
    out->abi_major = KEROSENE_ADDON_ABI_MAJOR;
    out->abi_minor = 1;
    snprintf(out->id, sizeof out->id, "io.github.larpcity.gg-police");
    snprintf(out->name, sizeof out->name, "GG Police");
    snprintf(out->version, sizeof out->version, "2.0.0");
    return KEROSENE_OK;
}

KEROSENE_EXPORT int32_t KEROSENE_CALL kerosene_addon_init(const KeroseneApiV1* api) {
    if (api->size < sizeof(KeroseneApiV1) || !KEROSENE_API_HAS(api, item_set_saved)) return KEROSENE_UNSUPPORTED_ABI;
    g_api = api;
    void* c = api->context;
    keepLoaded();
    // init runs again when the addon is switched back on: start clean, off duty.
    g_duty = g_noWantedOn = g_ignoreOn = false;
    g_savedMax = -1;
    g_car = Entity{};
    g_carBlip = 0;
    g_call = Callout{};
    for (Stop& x : g_stops) x = Stop{};
    g_work = Work{};
    g_posing = Entity{};
    g_offer = Offer{};
    g_promptShown = g_inTick = false;
    g_armRows = g_armNext = 0;
    g_pendingKey = 0;
    g_lastSlow = g_lastLook = -1.0;  // (g_notes stay: your weapons can still be put back)
    g_waiting = false;
    g_carKey = 0;
    snprintf(g_status, sizeof g_status, "Off duty");
    g_haveBridge = larpbridge::find(api, &g_bridge);
    g_gg = g_gg ? g_gg : findGg();  // what larp offers decides which rows work
    checkNatives();
    g_left = g_noted = Left::read();
    api->register_tick(c, onTick, nullptr);
    api->subscribe(c, KEROSENE_EVENT_EFFECTS_OFF, onEffectsOff, nullptr);
    api->subscribe(c, KEROSENE_EVENT_ENTITY_SPAWNED, onSpawned, nullptr);

    const KeroMenu page = api->menu_create(c, "GG Police");
    api->add_header(c, page, "LarpCity V2");
    api->add_info(c, page, "Duty", "Go on duty in GG Mod (F9) > Addons > Police.", infoDuty, nullptr);
    api->add_action(c, page, "End Duty", "Off duty at once: all undone but your weapons (F9).", onEndDuty, nullptr);
    ggRegister();
    return KEROSENE_OK;
}

KEROSENE_EXPORT void KEROSENE_CALL kerosene_addon_shutdown(void) {
    g_live.store(false);
    dutyOffNow();  // the markers, the wanted limit, the police, the people, you: back as the game had them
    g_cmds.store(0);
    g_presses.store(0);
    g_api = nullptr;
}
}  // extern "C"
