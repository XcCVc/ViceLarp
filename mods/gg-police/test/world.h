// The made-up game GG Police is tested in: a world of people and vehicles that answers its natives, larp's GG Engine
// table, and a Kerosene. It is strict where the real one would crash or misbehave: anything asked of someone who isn't
// there is counted (W.badAsks), and so is anything done to someone who must be left alone, is dead or is gone
// (W.badTouches). Every test ends with both at 0.
#pragma once
#define NOMINMAX
#include <windows.h>

#include <algorithm>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <map>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "gg_engine.h"
#include "kerosene_addon.h"
#include "larp_bridge.h"
#include "../police_natives.h"
#include "../police_person.h"

namespace {
int g_fails = 0, g_checks = 0;
void ck(bool pass, const char* what) {
    ++g_checks;
    if (!pass) ++g_fails;
    std::printf("%s  %s\n", pass ? "ok  " : "FAIL", what);
}
void ckf(bool pass, const char* fmt, ...) {
    char what[256];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(what, sizeof what, fmt, ap);
    va_end(ap);
    ck(pass, what);
}

// ---- the natives the world answers: the addon's own ids, and two it must never call
using namespace pn::id;
constexpr uint64_t GET_CLOSEST_VEHICLE = 0xC9BAE7E4AD0BA2FCull, GET_CLOSEST_PED = 0x58807E9B3CC54789ull;
// What the addon changes in the game: none of these may run while there is no player, it is dead or loading.
const uint64_t kActions[] = {SET_MAX_WANTED_LEVEL, CLEAR_PLAYER_WANTED_LEVEL, SET_DISABLE_PLAYER_WANTED_LEVEL,
                             SET_POLICE_IGNORE_PLAYER, BLIP_ADD_FOR_COORDS, SET_BLIP_COORDS, REMOVE_BLIP,
                             SET_PED_INTO_VEHICLE, SET_VEHICLE_FIXED, CLEAR_PED_TASKS, SET_BLOCKING_OF_NON_TEMPORARY_EVENTS,
                             SET_PED_KEEP_TASK, TASK_HANDS_UP, TASK_FLEE_PED, TASK_COMBAT_PED, TASK_STAND_STILL,
                             TASK_FOLLOW_TO_OFFSET_OF_ENTITY, TASK_LEAVE_ANY_VEHICLE, TASK_START_SCENARIO_IN_PLACE_HASH,
                             SET_ENTITY_HEADING, REMOVE_PED_WEAPONS_OF_TYPE, SET_PED_MONEY, DELETE_PED, CUFF_PED, UNCUFF_PED,
                             GET_PED_NEARBY_PEDS, GET_PED_NEARBY_VEHICLES, GET_ENTITY_PLAYER_IS_FREE_AIMING_AT};
constexpr uint64_t kStanier = 0xBF0A70C52349C98Full, kBuzzard = 0x964E35F77D2E6F77ull;
using gg::n::joaat;
constexpr uint32_t kServicePistol = 0xC79AFBE5u, kCarbine = 0xB4CEB6BDu, kKnifeW = 0x6A3089E9u, kFlashlightW = 0xEBA4BBDEu,
                   kOddPistol = 0x5875B5DCu;  // a handgun the game carries as a long gun, made up to test the second try
constexpr uint32_t kInspectAnim = 0xA1784D18u, kNotebookAnim = 0x34609DACu, kPhoneAnim = 0x924F0761u, kGuardAnim = 0x797321EBu,
                   kSceneAnim = 0x5CE7E000u;  // what a scene, or you, had you do since

// The cells each native takes, counted by hand from its line in ViceHook's natives.h (an entity or a vector is two).
const std::map<uint64_t, int> kCells = {
    {PLAYER_PED_ID, 0}, {DOES_ENTITY_EXIST, 2}, {IS_ENTITY_DEAD, 2}, {IS_ENTITY_A_PED, 2}, {GET_ENTITY_COORDS, 3}, {GET_ENTITY_MODEL, 2},
    {SET_ENTITY_HEADING, 3}, {SET_MAX_WANTED_LEVEL, 1}, {GET_MAX_WANTED_LEVEL, 0}, {CLEAR_PLAYER_WANTED_LEVEL, 2},
    {SET_DISABLE_PLAYER_WANTED_LEVEL, 3}, {SET_POLICE_IGNORE_PLAYER, 3}, {BLIP_ADD_FOR_COORDS, 3}, {DOES_BLIP_EXIST, 1}, {SET_BLIP_COORDS, 3},
    {REMOVE_BLIP, 1}, {GET_VEHICLE_PED_IS_USING, 3}, {SET_VEHICLE_FIXED, 2}, {SET_VEHICLE_ENGINE_HEALTH, 3}, {SET_VEHICLE_BODY_HEALTH, 3},
    {SET_VEHICLE_PETROL_TANK_HEALTH, 3}, {SET_VEHICLE_DIRT_LEVEL, 3}, {GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, 2}, {GET_ENTITY_POPULATION_TYPE, 2},
    {IS_PED_IN_ANY_VEHICLE, 5}, {IS_PED_HUMAN, 2}, {IS_PED_MALE, 2}, {GET_PED_RELATIONSHIP_GROUP_HASH, 2},
    {SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, 3}, {SET_PED_KEEP_TASK, 3}, {TASK_HANDS_UP, 7}, {TASK_FLEE_PED, 6}, {TASK_COMBAT_PED, 8},
    {TASK_STAND_STILL, 3}, {TASK_FOLLOW_TO_OFFSET_OF_ENTITY, 14}, {TASK_LEAVE_ANY_VEHICLE, 4}, {TASK_START_SCENARIO_IN_PLACE_HASH, 8},
    {GET_PED_IN_VEHICLE_SEAT, 3}, {HAS_PED_GOT_WEAPON, 5}, {IS_WEAPON_VALID, 1}, {REMOVE_PED_WEAPONS_OF_TYPE, 4}, {GET_PED_MONEY, 2},
    {SET_PED_MONEY, 3}, {SET_ENTITY_AS_MISSION_ENTITY, 4}, {DELETE_PED, 1}, {CUFF_PED, 2}, {UNCUFF_PED, 2}, {IS_PED_CUFFED, 2},
    {CLEAR_PED_TASKS, 4}, {SET_PED_INTO_VEHICLE, 5}, {IS_VEHICLE_SEAT_FREE, 3}, {GET_PLAYERS_LAST_VEHICLE, 0}, {GET_PLAYER_INDEX, 0},
    {IS_PED_A_PLAYER, 2}, {GET_PED_NEARBY_PEDS, 4}, {GET_PED_NEARBY_VEHICLES, 3}, {GET_WEAPONTYPE_GROUP, 1}, {IS_ENTITY_IN_AIR, 2},
    {IS_PED_SWIMMING, 2}, {GET_ENTITY_SPEED, 2}, {IS_ENTITY_A_VEHICLE, 2}, {IS_SCREEN_FADED_IN, 0}, {GET_IS_LOADING_SCREEN_ACTIVE, 0},
    {IS_PLAYER_SWITCH_IN_PROGRESS, 0}, {GET_PERSCHAR_INDEX_FROM_PED_INDEX, 2}, {GET_PERSCHAR_CHARACTER_HASH, 2},
    {SET_ENTITY_AS_NO_LONGER_NEEDED, 1}, {IS_PED_USING_ANY_SCENARIO, 3}, {PED_HAS_USE_SCENARIO_TASK, 2},
};

// ---- the world ------------------------------------------------------------------------------------------------
enum class Doing { Own, HandsUp, Flee, Combat, Stand, Follow, Leave };
struct Ped {
    float x = 0, y = 0, z = 1;
    bool exists = true, dead = false, player = false, inCar = false;
    bool human = true;  // false: a dog, a bird
    bool ped = true;  // false: the game reused the handle for something that isn't a person
    bool male = true;
    uint32_t pop = 4;  // the street's own people
    uint32_t side = 0x1111u;
    bool record = false;  // the game keeps a record of them, as of its lasting characters
    uint32_t story = 0;   // ... and it is a story character's
    uint64_t model = 0x7EE700000000ull;
    uint64_t in = 0;      // the vehicle they sit in (with inCar)
    std::set<uint32_t> weapons;
    int money = 0;
    bool blocking = false, keep = false, cuffed = false;
    // Made a mission's (SET_ENTITY_AS_MISSION_ENTITY): never streamed out until given back. The type stays 7 after it.
    enum class Owned { Never, Yes, GivenBack } owned = Owned::Never;
    Doing doing = Doing::Own;
    float pace = 0.f;
    int handsUp = 0, flee = 0, cleared = 0, handsMs = 0, combat = 0, left = 0;
    bool untouched() const { return owned != Owned::Yes && !blocking && !keep && !cuffed && doing != Doing::HandsUp && doing != Doing::Stand && doing != Doing::Follow && doing != Doing::Combat; }
};
struct Vehicle {
    float x = 0, y = 0;
    bool exists = true, dead = false, air = false;
    float speed = 0.f;
    uint64_t model = 0xCA4;
    std::map<int, uint64_t> seats;  // -1 the driver
    int seatCount = 4;              // with the driver's
};
struct Blip {
    uint32_t style;
    float x, y;
};
constexpr uint64_t kJason = 0x5EED00000000ABCDull, kLucia = 0x5EED00000000DCBAull;  // made up: two characters
constexpr uint64_t kPlayer = 0x10, kCar = 0x20, kPedBase = 0x100, kVehBase = 0x10000, kRecordBase = 0x20000;
struct World {
    bool player = true, dead = false, faded = true, loading = false, switching = false;
    float x = 0.f, y = 0.f, z = 1.f;
    bool inCar = false, air = false, swims = false;
    uint64_t in = kCar;  // with inCar: which vehicle
    float speed = 0.f, heading = 0.f;
    uint64_t who = kJason;  // the character played
    uint32_t pose = 0;      // the scenario animation you play
    int poses = 0;
    // the patrol vehicle's place: one Kerosene makes and may take away again
    bool carExists = false, carDead = false, driverFree = true;
    uint64_t carModel = 0;  // the model of the vehicle behind the handle kCar
    std::map<int, uint64_t> carSeats;
    float cx = 10.f, cy = 0.f;
    int wanted = 0, maxWanted = 5, seat = 99;
    bool wantedOff = false, ignored = false;
    uint64_t aimed = 0, lastVehicle = 0;
    std::vector<Ped> peds;
    std::vector<Vehicle> vehs;
    int nearbyMode = 0;  // 0 the game's array, 1 a null pointer, 2 a pointer to nowhere, 3 a count too large to be true
    uint64_t arr[5 + 2 * 80] = {}, varr[5 + 2 * 80] = {};
    std::map<int, Blip> blips;
    int nextBlip = 100, blipRemoves = 0, badRemoves = 0, badMoves = 0, fixed = 0;
    std::map<uint64_t, int> calls;
    int badAsks = 0, badTouches = 0, badCells = 0;
    bool cuffsHold = true, keepsGuns = false, keepsPeople = false;
    uint64_t faultIn = 0;  // the native that faults (the tick never comes back from it)
    int faults = 0;
} W;
void* g_mainFiber = nullptr;  // where a faulting tick's fiber is left from

// Whether you play one of the addon's own animations: the only ones it may end.
bool posing() { return W.pose == kInspectAnim || W.pose == kNotebookAnim || W.pose == kPhoneAnim || W.pose == kGuardAnim; }

float fl(uint64_t cell) {
    float f;
    std::memcpy(&f, &cell, 4);
    return f;
}
float hi(uint64_t cell) { return fl(cell >> 32); }
void retV(uint64_t* ret, float x, float y, float z) {
    float v[4] = {x, y, z, 0.f};
    std::memcpy(ret, v, 16);
}
Ped* pedOf(uint64_t a) {
    const uint64_t i = a - kPedBase;
    return a >= kPedBase && i < W.peds.size() ? &W.peds[size_t(i)] : nullptr;
}
Vehicle* vehOf(uint64_t a) {
    const uint64_t i = a - kVehBase;
    return a >= kVehBase && i < W.vehs.size() ? &W.vehs[size_t(i)] : nullptr;
}
bool entityThere(uint64_t a) {
    if (a == kPlayer) return W.player;
    if (a == kCar) return W.carExists;
    if (const Ped* p = pedOf(a)) return p->exists;
    if (const Vehicle* v = vehOf(a)) return v->exists;
    return false;
}
void leaveSeats(uint64_t ped) {
    for (Vehicle& v : W.vehs)
        for (auto it = v.seats.begin(); it != v.seats.end();) it = it->second == ped ? v.seats.erase(it) : std::next(it);
    for (auto it = W.carSeats.begin(); it != W.carSeats.end();) it = it->second == ped ? W.carSeats.erase(it) : std::next(it);
}
// The game takes a person or a vehicle away between two frames.
void vanish(size_t i) {
    leaveSeats(kPedBase + i);
    W.peds[i].exists = false;
}

int g_closest = 0;  // GET_CLOSEST_VEHICLE / GET_CLOSEST_PED, over the whole run
bool among(uint64_t id, std::initializer_list<uint64_t> ids) { return std::find(ids.begin(), ids.end(), id) != ids.end(); }
// Whether native `id` asks or does something of the entity in its first two cells, and what it may be done to.
bool ofEntity(uint64_t id) {
    return !among(id, {PLAYER_PED_ID, DOES_ENTITY_EXIST, IS_SCREEN_FADED_IN, GET_IS_LOADING_SCREEN_ACTIVE, IS_PLAYER_SWITCH_IN_PROGRESS,
                       GET_PLAYER_INDEX, GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, SET_MAX_WANTED_LEVEL, GET_MAX_WANTED_LEVEL, BLIP_ADD_FOR_COORDS,
                       DOES_BLIP_EXIST, SET_BLIP_COORDS, REMOVE_BLIP, IS_WEAPON_VALID, GET_WEAPONTYPE_GROUP, GET_PLAYERS_LAST_VEHICLE,
                       DELETE_PED, SET_ENTITY_AS_NO_LONGER_NEEDED, GET_PERSCHAR_CHARACTER_HASH});
}
bool touches(uint64_t id) {
    return among(id, {SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, SET_PED_KEEP_TASK, TASK_HANDS_UP, TASK_FLEE_PED, TASK_COMBAT_PED, TASK_STAND_STILL,
                      TASK_FOLLOW_TO_OFFSET_OF_ENTITY, TASK_LEAVE_ANY_VEHICLE, TASK_START_SCENARIO_IN_PLACE_HASH, CLEAR_PED_TASKS,
                      SET_PED_INTO_VEHICLE, REMOVE_PED_WEAPONS_OF_TYPE, SET_PED_MONEY, SET_ENTITY_AS_MISSION_ENTITY, DELETE_PED, CUFF_PED, UNCUFF_PED,
                      SET_ENTITY_HEADING, SET_ENTITY_AS_NO_LONGER_NEEDED});
}
void complain(const char* what, uint64_t id, uint64_t who, int* count) {
    if (++*count <= 5) std::printf("      %s: native %016llX on %llX\n", what, (unsigned long long)id, (unsigned long long)who);
}
void strict(uint64_t id, uint64_t who) {
    if (ofEntity(id) && !entityThere(who)) return complain("asked of no one", id, who, &W.badAsks);
    if (!touches(id)) return;
    if (who == kPlayer) {  // you: only your own animation, the way you face and your seat
        if (W.dead || !among(id, {TASK_START_SCENARIO_IN_PLACE_HASH, CLEAR_PED_TASKS, SET_ENTITY_HEADING, SET_PED_INTO_VEHICLE}))
            complain("done to you", id, who, &W.badTouches);
        if (id == CLEAR_PED_TASKS && !posing()) complain("ended what you do, which isn't the addon's", id, who, &W.badTouches);
        return;
    }
    const Ped* p = pedOf(who);
    if (!p || !p->exists || !p->ped || p->dead || p->player || !p->human || p->owned == Ped::Owned::GivenBack ||
        (p->owned == Ped::Owned::Never && (p->pop < 1 || p->pop > 5)) || p->side == pn::kCops || p->story)
        complain("done to someone left alone", id, who, &W.badTouches);
}

uint32_t groupOf(uint32_t w) {
    switch (w) {
    case kServicePistol:
    case kOddPistol: return joaat("GROUP_PISTOL");
    case kCarbine: return joaat("GROUP_RIFLE");
    case kKnifeW: return joaat("GROUP_MELEE");
    default: return 0x7001u;  // a tool
    }
}
int carryClassOf(uint32_t w) { return w == kServicePistol ? 2 : w == kCarbine || w == kOddPistol ? 3 : 1; }

void fillNearby(uint64_t* arr, uint64_t base, size_t n) {
    n = n < 80 ? n : 80;
    arr[2] = W.nearbyMode == 3 ? 0xFFFFFFFFFFull : n;
    for (size_t i = 0; i < n; ++i) {
        arr[5 + i * 2] = base + i;
        arr[6 + i * 2] = 1;
    }
}
uint64_t nearbyAt(const uint64_t* arr) {
    return W.nearbyMode == 1 ? 0 : (W.nearbyMode == 2 ? 0x00007FFE12345000ull : reinterpret_cast<uint64_t>(arr));
}
void retE(uint64_t* ret, uint64_t e) {
    ret[0] = e;
    ret[1] = e ? 1 : 0;
}
void native(uint64_t id, const uint64_t* a, int count, uint64_t* ret) {
    ++W.calls[id];
    const auto cells = kCells.find(id);
    if ((cells == kCells.end() || cells->second != count) && ++W.badCells <= 5)
        std::printf("      native %016llX called with %d cells, natives.h has %d\n", (unsigned long long)id, count, cells == kCells.end() ? -1 : cells->second);
    if (id == GET_CLOSEST_VEHICLE || id == GET_CLOSEST_PED) ++g_closest;
    if (W.faultIn == id && g_mainFiber) {  // the fault: this tick is never gone on with, as when Kerosene caught it
        ++W.faults;
        SwitchToFiber(g_mainFiber);
    }
    strict(id, id == DELETE_PED || id == SET_ENTITY_AS_NO_LONGER_NEEDED ? *reinterpret_cast<const uint64_t*>(a[0]) : a[0]);
    Ped* p = pedOf(a[0]);
    Vehicle* v = vehOf(a[0]);
    const bool on = (a[2] & 0xFF) != 0;
    switch (id) {
    case PLAYER_PED_ID: retE(ret, W.player ? kPlayer : 0); break;
    case DOES_ENTITY_EXIST: ret[0] = entityThere(a[0]); break;
    case IS_ENTITY_A_PED: ret[0] = a[0] == kPlayer || (p && p->ped); break;
    case IS_ENTITY_A_VEHICLE: ret[0] = (a[0] == kCar && W.carExists) || (v && v->exists); break;
    case GET_ENTITY_MODEL: ret[0] = a[0] == kPlayer ? W.who : a[0] == kCar ? W.carModel : p ? p->model : v ? v->model : 0; break;
    case IS_PED_HUMAN: ret[0] = a[0] == kPlayer || (p && p->human); break;
    case IS_PED_MALE: ret[0] = p && p->male; break;
    case IS_ENTITY_DEAD: ret[0] = a[0] == kPlayer ? W.dead : a[0] == kCar ? W.carDead : p ? p->dead : v && v->dead; break;
    case IS_PED_A_PLAYER: ret[0] = a[0] == kPlayer || (p && p->player); break;
    case GET_PED_RELATIONSHIP_GROUP_HASH: ret[0] = p ? p->side : 0; break;
    case GET_PERSCHAR_INDEX_FROM_PED_INDEX: retE(ret, p && (p->record || p->story) ? kRecordBase + (a[0] - kPedBase) : 0); break;
    case GET_PERSCHAR_CHARACTER_HASH: {
        const Ped* of = pedOf(a[0] - kRecordBase + kPedBase);
        if (a[0] < kRecordBase || !of) complain("not a character's record", id, a[0], &W.badAsks);
        else ret[0] = of->story;
        break;
    }
    case GET_ENTITY_COORDS:
        if (p) retV(ret, p->x, p->y, p->z);
        else if (v) retV(ret, v->x, v->y, 1.f);
        else if (a[0] == kCar || (a[0] == kPlayer && W.inCar && W.in == kCar)) retV(ret, W.cx, W.cy, 1.f);
        else retV(ret, W.x, W.y, W.z);
        break;
    case GET_ENTITY_SPEED: {
        const float s = a[0] == kPlayer ? W.speed : v ? v->speed : 0.f;
        std::memcpy(ret, &s, 4);
        break;
    }
    case IS_ENTITY_IN_AIR: ret[0] = a[0] == kPlayer ? W.air : v && v->air; break;
    case IS_PED_SWIMMING: ret[0] = a[0] == kPlayer && W.swims; break;
    case GET_VEHICLE_PED_IS_USING: retE(ret, a[0] == kPlayer ? (W.inCar ? W.in : 0) : p && p->inCar ? p->in : 0); break;
    case IS_PED_IN_ANY_VEHICLE: ret[0] = a[0] == kPlayer ? W.inCar : (p && p->inCar); break;
    case GET_PLAYERS_LAST_VEHICLE: retE(ret, W.lastVehicle); break;
    case GET_PED_IN_VEHICLE_SEAT:
    case IS_VEHICLE_SEAT_FREE: {
        const int seat = int(int32_t(uint32_t(a[2])));
        const std::map<int, uint64_t>* seats = v ? &v->seats : a[0] == kCar ? &W.carSeats : nullptr;
        const auto it = seats ? seats->find(seat) : std::map<int, uint64_t>::const_iterator();
        const uint64_t who = seats && it != seats->end() ? it->second : 0;
        if (id == GET_PED_IN_VEHICLE_SEAT) retE(ret, who);
        else ret[0] = seats && !who && seat < (v ? v->seatCount - 1 : 3) && (a[0] != kCar || seat != -1 || W.driverFree);
        break;
    }
    case IS_SCREEN_FADED_IN: ret[0] = W.faded; break;
    case GET_IS_LOADING_SCREEN_ACTIVE: ret[0] = W.loading; break;
    case IS_PLAYER_SWITCH_IN_PROGRESS: ret[0] = W.switching; break;
    case GET_PLAYER_INDEX: ret[0] = 0; break;
    case GET_ENTITY_PLAYER_IS_FREE_AIMING_AT: {
        uint64_t* out = reinterpret_cast<uint64_t*>(a[1]);
        out[0] = W.aimed;
        out[1] = W.aimed ? 1 : 0;
        ret[0] = W.aimed != 0;
        break;
    }
    case GET_ENTITY_POPULATION_TYPE: ret[0] = p ? p->pop : 0; break;
    case GET_PED_NEARBY_PEDS:
        fillNearby(W.arr, kPedBase, W.peds.size());
        *reinterpret_cast<uint64_t*>(a[2]) = nearbyAt(W.arr);
        break;
    case GET_PED_NEARBY_VEHICLES:
        fillNearby(W.varr, kVehBase, W.vehs.size());
        *reinterpret_cast<uint64_t*>(a[2]) = nearbyAt(W.varr);
        break;
    case SET_MAX_WANTED_LEVEL: W.maxWanted = int(uint32_t(a[0])); break;
    case GET_MAX_WANTED_LEVEL: ret[0] = uint32_t(W.maxWanted); break;
    case CLEAR_PLAYER_WANTED_LEVEL: W.wanted = 0; break;
    case SET_DISABLE_PLAYER_WANTED_LEVEL: W.wantedOff = on; break;
    case SET_POLICE_IGNORE_PLAYER: W.ignored = on; break;
    case BLIP_ADD_FOR_COORDS: {
        const int b = W.nextBlip++;
        W.blips[b] = Blip{uint32_t(a[0]), fl(a[1]), hi(a[1])};
        ret[0] = uint32_t(b);
        break;
    }
    case DOES_BLIP_EXIST: ret[0] = W.blips.count(int(uint32_t(a[0]))) ? 1 : 0; break;
    case SET_BLIP_COORDS: {
        auto it = W.blips.find(int(uint32_t(a[0])));
        if (it != W.blips.end()) {
            it->second.x = fl(a[1]);
            it->second.y = hi(a[1]);
            ret[0] = 1;
        } else {
            ++W.badMoves;  // a marker the game no longer has
        }
        break;
    }
    case REMOVE_BLIP:  // the address of a 16-byte cell with the id: a bare id read as an address would crash the game
        if (a[0] < 0x10000) {
            ++W.badRemoves;
        } else {
            W.blips.erase(int(uint32_t(*reinterpret_cast<const uint64_t*>(a[0]))));
            ++W.blipRemoves;
        }
        break;
    case SET_PED_INTO_VEHICLE: {
        const int seat = int(int32_t(uint32_t(a[4])));
        if (a[0] == kPlayer) {
            W.inCar = true;
            W.in = a[2];
            W.seat = seat;
        } else if (p) {
            Vehicle* to = vehOf(a[2]);
            leaveSeats(a[0]);
            (to ? to->seats : W.carSeats)[seat] = a[0];
            p->inCar = true;
            p->in = a[2];
        }
        break;
    }
    case SET_VEHICLE_FIXED: ++W.fixed; break;
    case SET_BLOCKING_OF_NON_TEMPORARY_EVENTS:
        if (p) p->blocking = on;
        break;
    case SET_PED_KEEP_TASK:
        if (p) p->keep = on;
        break;
    case TASK_HANDS_UP:
        if (p) {
            ++p->handsUp;
            p->handsMs = int(uint32_t(a[2]));
            p->doing = Doing::HandsUp;
        }
        break;
    case TASK_FLEE_PED:
        if (p) ++p->flee, p->doing = Doing::Flee;
        break;
    case TASK_COMBAT_PED:
        if (p) ++p->combat, p->doing = Doing::Combat;
        break;
    case TASK_STAND_STILL:
        if (p) p->doing = Doing::Stand;
        break;
    case TASK_FOLLOW_TO_OFFSET_OF_ENTITY:
        if (p) p->doing = Doing::Follow, p->pace = fl(a[6]);
        break;
    case TASK_LEAVE_ANY_VEHICLE:  // out a moment later (world step)
        if (p) p->doing = Doing::Leave, p->left = 45;
        break;
    case CLEAR_PED_TASKS:
        if (a[0] == kPlayer) W.pose = 0;
        if (p) ++p->cleared, p->doing = Doing::Own;
        break;
    case TASK_START_SCENARIO_IN_PLACE_HASH:
        if (a[0] == kPlayer) W.pose = uint32_t(a[2]), ++W.poses;
        break;
    case IS_PED_USING_ANY_SCENARIO:
    case PED_HAS_USE_SCENARIO_TASK: ret[0] = a[0] == kPlayer && W.pose != 0; break;
    case SET_ENTITY_HEADING:
        if (a[0] == kPlayer) W.heading = fl(a[2]);
        break;
    case HAS_PED_GOT_WEAPON: ret[0] = p && p->weapons.count(uint32_t(a[2])); break;
    case IS_WEAPON_VALID: ret[0] = among(a[0], {kServicePistol, kCarbine, kKnifeW, kFlashlightW, kOddPistol}); break;
    case GET_WEAPONTYPE_GROUP: ret[0] = groupOf(uint32_t(a[0])); break;
    case REMOVE_PED_WEAPONS_OF_TYPE:
        if (p && !W.keepsGuns)
            for (const uint32_t w : p->weapons)
                if (carryClassOf(w) == int(uint32_t(a[2]))) {
                    p->weapons.erase(w);
                    break;
                }
        break;
    case GET_PED_MONEY: ret[0] = p ? uint32_t(p->money) : 0; break;
    case SET_PED_MONEY:
        if (p) p->money = int(uint32_t(a[2]));
        break;
    case CUFF_PED:
        if (p) p->cuffed = true;
        break;
    case UNCUFF_PED:
        if (p) p->cuffed = false;
        break;
    case IS_PED_CUFFED: ret[0] = p && p->cuffed && W.cuffsHold; break;
    case SET_ENTITY_AS_MISSION_ENTITY:
        if (p) p->owned = Ped::Owned::Yes, p->pop = 7;
        break;
    case SET_ENTITY_AS_NO_LONGER_NEEDED: {
        uint64_t* ref = reinterpret_cast<uint64_t*>(a[0]);
        if (Ped* of = pedOf(ref[0])) of->owned = Ped::Owned::GivenBack;
        ref[0] = ref[1] = 0;
        break;
    }
    case DELETE_PED: {
        uint64_t* ref = reinterpret_cast<uint64_t*>(a[0]);
        if (pedOf(ref[0]) && !W.keepsPeople) {
            vanish(size_t(ref[0] - kPedBase));
            ref[0] = ref[1] = 0;
        }
        break;
    }
    default: break;  // every other native: zeros
    }
}
// A frame of the world's own: who was told to get out is out a moment later.
void worldFrame() {
    if (W.dead) W.pose = 0;
    if (W.pose && (!W.player || !W.faded || W.loading || W.switching)) W.pose = kSceneAnim;  // the scene has you do its own
    for (size_t i = 0; i < W.peds.size(); ++i) {
        Ped& p = W.peds[i];
        if (p.doing != Doing::Leave || --p.left > 0) continue;
        if (p.inCar) leaveSeats(kPedBase + i);
        p.inCar = false;
        p.doing = Doing::Own;
    }
}
std::set<uint64_t> g_missing;  // natives this "game build" lacks (nativeExists says no)
int nativeThere(uint64_t id) { return g_missing.count(id) ? 0 : 1; }
int callsOf(uint64_t id) {
    auto it = W.calls.find(id);
    return it == W.calls.end() ? 0 : it->second;
}
int totalCalls() {
    int n = 0;
    for (const auto& c : W.calls) n += c.second;
    return n;
}

// ---- the bridge (bridge mode only) ------------------------------------------------------------------------------
struct BridgeLog {
    int spawns = 0, loadouts = 0, carried = 0;
    int32_t spawnR = KEROSENE_OK, loadoutR = KEROSENE_OK, carriedR = KEROSENE_OK;
    uint64_t key = 0;
    std::string setup, label, name;
    std::vector<uint32_t> weapons, carrying;
} B;
int32_t KEROSENE_CALL bSpawn(uint64_t key, const char* setup, const char* label) {
    ++B.spawns;
    B.key = key;
    B.setup = setup ? setup : "";
    B.label = label ? label : "";
    return B.spawnR;
}
int32_t KEROSENE_CALL bLoadout(const uint32_t* w, uint32_t count, const char* name) {
    ++B.loadouts;
    B.weapons.assign(w, w + count);
    B.name = name ? name : "";
    return B.loadoutR;
}
int32_t KEROSENE_CALL bCarried(uint32_t* out, uint32_t cap, uint32_t* count) {
    ++B.carried;
    *count = 0;
    if (B.carriedR != KEROSENE_OK) return B.carriedR;
    for (uint32_t h : B.carrying)
        if (*count < cap) out[(*count)++] = h;
    return KEROSENE_OK;
}
int bridgeCalls() { return B.spawns + B.loadouts + B.carried; }
int actions() {
    int n = bridgeCalls();
    for (uint64_t id : kActions) n += callsOf(id);
    return n;
}

// ---- the fake GG Engine table -----------------------------------------------------------------------------------
struct Control {
    std::string page, label, about, why, text;
    GgOnInt onInt = nullptr;
    GgOnFloat onFloat = nullptr;
    GgOnPress onPress = nullptr;
    void* user = nullptr;
    float value = 0.f, initial = 0.f;
    int kind = 0;  // 0 toggle, 1 choice or slider, 2 button, 3 label
};
// The prompt at the top of the screen, as larp has it: over a second after it was last said (by the test's clock).
struct Prompt {
    std::string about, first, second;
    int keys[2] = {0, 0};
    GgOnInt onPress = nullptr;
    void* user = nullptr;
    double until = 0.0;
    int said = 0;
} g_prompt;
double g_time = 0.0;  // the seconds the test has played
bool prompting() { return !g_prompt.first.empty() && g_time < g_prompt.until; }
std::vector<Control> g_controls;
std::string g_page, g_note;
bool g_menuOpen = false;
std::map<std::string, float> g_kept;   // the values larp kept from the last run (by label), as larp's settings hold them
std::map<std::string, float> g_saved;  // what set_value and the menu kept for the next run
std::vector<std::pair<int, float>> g_later;  // kept values larp hands back later, on its own thread, menu closed

int32_t addControl(const char* label, const char* about, float initial, int kind) {
    for (size_t i = 0; i < g_controls.size(); ++i)
        if (g_controls[i].label == label) {  // the mod started again: the same row, usable until it says otherwise (as larp)
            g_controls[i].why.clear();
            return int32_t(i);
        }
    Control c;
    c.page = g_page;
    c.label = label;
    c.about = about ? about : "";
    c.value = c.initial = initial;
    c.kind = kind;
    g_controls.push_back(c);
    const int32_t id = int32_t(g_controls.size() - 1);
    auto k = g_kept.find(label);
    if (k != g_kept.end() && kind < 2 && k->second != initial) {  // as larp's restore(): the value now, the call later
        g_controls.back().value = k->second;
        g_later.emplace_back(id, k->second);
    }
    return id;
}
GgApi g_table;
void makeTable() {
    GgApi& t = g_table;
    t.version = 5;
    t.size = uint32_t(sizeof(GgApi));
    t.register_mod = [](const char*, const char*, const char*, const char*) -> int32_t { return 0; };
    t.add_toggle = [](int32_t, const char* l, const char* about, int32_t initial, GgOnInt f, void* u) -> int32_t {
        const int32_t i = addControl(l, about, float(initial), 0);
        g_controls[size_t(i)].onInt = f;
        g_controls[size_t(i)].user = u;
        return i;
    };
    t.add_slider = [](int32_t, const char* l, const char* about, float, float, float, float initial, GgOnFloat f, void* u) -> int32_t {
        const int32_t i = addControl(l, about, initial, 1);
        g_controls[size_t(i)].onFloat = f;
        g_controls[size_t(i)].user = u;
        return i;
    };
    t.add_choice = [](int32_t, const char* l, const char* about, const char* const*, int32_t, int32_t initial, GgOnInt f, void* u) -> int32_t {
        const int32_t i = addControl(l, about, float(initial), 1);
        g_controls[size_t(i)].onInt = f;
        g_controls[size_t(i)].user = u;
        return i;
    };
    t.add_button = [](int32_t, const char* l, const char* about, GgOnPress f, void* u) -> int32_t {
        const int32_t i = addControl(l, about, 0.f, 2);
        g_controls[size_t(i)].onPress = f;
        g_controls[size_t(i)].user = u;
        return i;
    };
    t.add_label = [](int32_t, const char* l, const char* text) -> int32_t {
        const int32_t i = addControl(l, "", 0.f, 3);
        g_controls[size_t(i)].text = text ? text : "";
        return i;
    };
    t.set_label = [](int32_t c, const char* text) -> int32_t {
        if (c < 0 || size_t(c) >= g_controls.size()) return 0;
        g_controls[size_t(c)].text = text ? text : "";
        return 1;
    };
    t.get_value = [](int32_t c) -> float { return c >= 0 && size_t(c) < g_controls.size() ? g_controls[size_t(c)].value : 0.f; };
    t.set_value = [](int32_t c, float v) -> int32_t {
        if (c < 0 || size_t(c) >= g_controls.size()) return 0;
        g_controls[size_t(c)].value = v;
        g_saved[g_controls[size_t(c)].label] = v;
        return 1;
    };
    t.notify = [](const char* text) { g_note = text ? text : ""; };
    t.menu_open = []() -> int32_t { return g_menuOpen ? 1 : 0; };
    t.fps = []() -> float { return 60.f; };
    t.log = [](const char*) {};
    t.set_page = [](int32_t, const char* p) -> int32_t {
        g_page = p ? p : "";
        return 1;
    };
    t.bench_begin = [](float, const char*) -> int32_t { return 0; };
    t.bench_end = []() -> int32_t { return 0; };
    t.bench_left = []() -> float { return -1.f; };
    t.bench_say = [](const char*) {};
    t.overlay_hidden = [](int32_t) {};
    t.photo = []() -> int32_t { return 0; };
    t.photo_filter = [](int32_t) {};
    t.set_disabled = [](int32_t c, const char* why) -> int32_t {
        if (c < 0 || size_t(c) >= g_controls.size()) return 0;
        g_controls[size_t(c)].why = why ? why : "";
        return 1;
    };
    t.look_assist = [](float, float, float) -> int32_t { return 0; };
    t.prompt = [](const char* about, const char* first, const char* second, int32_t k1, int32_t k2, GgOnInt f, void* u) -> int32_t {
        g_prompt.about = about ? about : "";
        g_prompt.first = first ? first : "";
        g_prompt.second = second ? second : "";
        g_prompt.keys[0] = k1;
        g_prompt.keys[1] = k2;
        g_prompt.onPress = f;
        g_prompt.user = u;
        g_prompt.until = g_time + 1.0;
        ++g_prompt.said;
        return g_prompt.first.empty() ? 0 : 1;
    };
}
Control* control(const char* label) {
    for (Control& c : g_controls)
        if (c.label == label) return &c;
    return nullptr;
}
void missing(const char* label) {
    std::printf("FAIL  no row %s\n", label);
    ++g_fails;
}
// The kept values larp hands back on its own thread a moment later (menu closed).
void deliverLater() {
    for (auto& d : g_later) {
        Control& c = g_controls[size_t(d.first)];
        if (c.onInt) c.onInt(int32_t(d.second), c.user);
        if (c.onFloat) c.onFloat(d.second, c.user);
    }
    g_later.clear();
}
// You change a row in the open menu: kept for the next run, the mod called.
void set(const char* label, float v) {
    Control* c = control(label);
    if (!c) return missing(label);
    if (!c->why.empty()) return;  // larp refuses a greyed-out row
    const bool was = g_menuOpen;
    g_menuOpen = true;
    c->value = v;
    g_saved[c->label] = v;
    if (c->onInt) c->onInt(int32_t(v), c->user);
    if (c->onFloat) c->onFloat(v, c->user);
    g_menuOpen = was;
}
// You press a button in the open menu (larp refuses a greyed-out one).
void press(const char* label) {
    Control* c = control(label);
    if (!c) return missing(label);
    if (!c->why.empty() || !c->onPress) return;
    const bool was = g_menuOpen;
    g_menuOpen = true;
    c->onPress(c->user);
    g_menuOpen = was;
}
// The mod's own callback, greyed out or not: the mod must still not do it.
void pressAnyway(const char* label) {
    Control* c = control(label);
    if (!c) return missing(label);
    if (c->onPress) c->onPress(c->user);
}
// A switch reached anyway (an older larp that can't grey rows, or a value handed back): menu open, value set.
void setAnyway(const char* label, float v) {
    Control* c = control(label);
    if (!c) return missing(label);
    const bool was = g_menuOpen;
    g_menuOpen = true;
    c->value = v;
    if (c->onInt) c->onInt(int32_t(v), c->user);
    g_menuOpen = was;
}
// A press on the prompt (0 what it says, 1 the other), as larp passes it on: only while it is there.
bool promptPress(int which) {
    if (!prompting() || (which == 1 && g_prompt.second.empty()) || !g_prompt.onPress) return false;
    g_prompt.onPress(which, g_prompt.user);
    return true;
}
std::string whyOf(const char* label) {
    const Control* c = control(label);
    return c ? c->why : std::string("(no row)");
}
std::string textOf(const char* label) {
    const Control* c = control(label);
    return c ? c->text : std::string();
}
float valueOf(const char* label) {
    const Control* c = control(label);
    return c ? c->value : -1.f;
}
bool said(const char* part) { return g_note.find(part) != std::string::npos; }

// ---- the fake Kerosene ----------------------------------------------------------------------------------------
KeroTickFn g_tick = nullptr;
KeroEventFn g_effectsOff = nullptr, g_spawned = nullptr;
std::map<std::string, std::pair<KeroActionFn, void*>> g_f3Actions;
std::map<std::string, std::pair<KeroTextFn, void*>> g_f3Infos;
void ticks(int count, double dt = 1.0 / 60.0) {
    for (int i = 0; i < count; ++i) {
        g_time += dt;
        worldFrame();
        g_tick(nullptr, dt);
    }
}
// One tick on a fiber of its own: when a native faults (W.faultIn) it is left there for good, as Kerosene leaves it.
void riskyTick() {
    if (!g_mainFiber) g_mainFiber = ConvertThreadToFiber(nullptr);
    void* f = CreateFiber(0, [](void*) { ticks(1); SwitchToFiber(g_mainFiber); }, nullptr);
    SwitchToFiber(f);
    DeleteFiber(f);
}
void seconds(double s) { ticks(int(s * 60.0 + 0.5)); }
void effectsOff() {
    KeroEventV1 e{};
    e.type = KEROSENE_EVENT_EFFECTS_OFF;
    g_effectsOff(nullptr, &e);
}
void spawned(uint64_t model, uint64_t entity) {
    if (entity == kCar) W.carModel = model;
    KeroEntitySpawnedV1 d{};
    d.kind = KEROSENE_ENTITY_VEHICLE;
    d.model = model;
    d.entity[0] = entity;
    d.entity[1] = 1;
    KeroEventV1 e{};
    e.type = KEROSENE_EVENT_ENTITY_SPAWNED;
    e.data = &d;
    if (g_spawned) g_spawned(nullptr, &e);
}
std::string f3Info(const char* label) {
    auto it = g_f3Infos.find(label);
    if (it == g_f3Infos.end()) return "(none)";
    char buf[128] = {};
    it->second.first(it->second.second, buf, sizeof buf);
    return buf;
}

uint64_t g_people = 0;  // everyone is someone else, whatever handle they get
Ped pedAt(float x, float y) {
    Ped p;
    p.x = x;
    p.y = y;
    p.model += ++g_people;
    return p;
}
// A vehicle with a driver, who is added to the people.
Vehicle carWith(float x, float y, float speed = 0.f) {
    Vehicle v;
    v.x = x;
    v.y = y;
    v.speed = speed;
    Ped d = pedAt(x, y);
    d.inCar = true;
    d.in = kVehBase + W.vehs.size();
    v.seats[-1] = kPedBase + W.peds.size();
    W.peds.push_back(d);
    return v;
}
// Plain play on foot at the origin, nobody around, nothing pressed. (Anyone stopped is gone with the street they were on.)
void calm() {
    W.player = W.faded = true;
    W.dead = W.loading = W.switching = W.inCar = W.air = W.swims = false;
    W.x = W.y = W.speed = 0.f;
    W.aimed = W.lastVehicle = 0;
    W.peds.clear();
    W.vehs.clear();
    W.carSeats.clear();
    W.nearbyMode = 0;
    W.wanted = 0;
    W.cuffsHold = true;
    W.keepsGuns = W.keepsPeople = false;
    W.faultIn = 0;
    g_menuOpen = false;
    g_note.clear();
}
void resetCalls() {
    W.calls.clear();
    B.spawns = B.loadouts = B.carried = 0;
}
const char* const kStopRows[] = {"Stop", "Search", "Check ID", "Take the gun", "Cuff and arrest", "Lead them", "Put in the vehicle",
                                 "Hand over", "Fine", "Warn", "Let go", "Send off"};
const char* const kButtons[] = {"Clear wanted level", "Spawn patrol vehicle", "Get in patrol vehicle", "Repair patrol vehicle",
                                "Police loadout", "Put back my weapons", "Request a callout",
                                "Stop", "Search", "Check ID", "Take the gun", "Cuff and arrest", "Lead them", "Put in the vehicle",
                                "Hand over", "Fine", "Warn", "Let go", "Send off"};
void pressAll() {
    for (const char* b : kButtons) pressAnyway(b);
}
// A row pressed, and the frame that does it.
void tap(const char* row) {
    g_note.clear();
    press(row);
    ticks(1);
}
}  // namespace
