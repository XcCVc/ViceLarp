// The natives GG Police adds to GG Extras' gg_natives.h. Every id and argument shape is the one in ViceHook's natives.h
// (NativeDB, game build 1.0.2.1: NOTICE.md); none is guessed. Beside each: who has called it this way in this game
// build, and what came of it, as Kerosene's source, changelog and research notes tell.
//   "in game"      Kerosene calls it so and its notes say it works
//   "Kerosene"     Kerosene calls it so; no note says it was looked at
//   "nobody yet"   the name and the shape are known, no one has called it
// The last, and those only known to work on you but used on others here, are called through Untried, below.
// Each id is asked of the game (nativeExists) before the row that needs it is offered.
#pragma once
#include "gg_natives.h"

namespace pn {
using gg::Entity;
using gg::Vec3;
using gg::detail::call;

namespace id {
using namespace gg::n::id;  // GET_PLAYER_INDEX, IS_PED_A_PLAYER, GET_PED_NEARBY_PEDS, CLEAR_PED_TASKS, the seat natives ...
constexpr uint64_t PLAYER_PED_ID = 0x6471F11FF69D8A77ull;
constexpr uint64_t DOES_ENTITY_EXIST = 0xD1F0E9882BD42914ull;
constexpr uint64_t IS_ENTITY_DEAD = 0x18AFB44582A4E077ull;
constexpr uint64_t IS_ENTITY_A_PED = 0xD225B15A307E896Eull;
constexpr uint64_t GET_ENTITY_COORDS = 0x6C660BB25792A0F9ull;
constexpr uint64_t GET_ENTITY_MODEL = 0x6DEF2C9A2589560Cull;
constexpr uint64_t SET_ENTITY_HEADING = 0xBA3B9AE430D463F9ull;
constexpr uint64_t SET_MAX_WANTED_LEVEL = 0x11DC91E6D75B42D3ull;
constexpr uint64_t GET_MAX_WANTED_LEVEL = 0x1D4867B52FB3052Eull;
constexpr uint64_t CLEAR_PLAYER_WANTED_LEVEL = 0x6D738559B1B46693ull;
constexpr uint64_t SET_DISABLE_PLAYER_WANTED_LEVEL = 0xC6E004E4798B2EC7ull;
constexpr uint64_t SET_POLICE_IGNORE_PLAYER = 0x3CDC5451252F7504ull;
constexpr uint64_t BLIP_ADD_FOR_COORDS = 0x09692FFDAAB262ACull;
constexpr uint64_t DOES_BLIP_EXIST = 0xBF7F4C4E327D05E8ull;
constexpr uint64_t SET_BLIP_COORDS = 0x1DC2B631B0098B0Aull;
constexpr uint64_t REMOVE_BLIP = 0xB8555AB50D3C3625ull;
constexpr uint64_t GET_VEHICLE_PED_IS_USING = 0xE5D157829F6B52FEull;
constexpr uint64_t SET_VEHICLE_FIXED = 0x562E51A9867EED7Dull;
constexpr uint64_t SET_VEHICLE_ENGINE_HEALTH = 0x74B9AB107423A466ull;
constexpr uint64_t SET_VEHICLE_BODY_HEALTH = 0x0D73985FAA33551Bull;
constexpr uint64_t SET_VEHICLE_PETROL_TANK_HEALTH = 0x1C4136B3954D6E71ull;
constexpr uint64_t SET_VEHICLE_DIRT_LEVEL = 0x116EA2F58A73CB9Full;
constexpr uint64_t GET_ENTITY_PLAYER_IS_FREE_AIMING_AT = 0xF47CF152597E83EEull;
constexpr uint64_t GET_ENTITY_POPULATION_TYPE = 0x492847A4521D779Dull;
constexpr uint64_t IS_PED_IN_ANY_VEHICLE = 0xE2DA35F466854298ull;
constexpr uint64_t IS_PED_HUMAN = 0x566D8862467FF9E2ull;
constexpr uint64_t IS_PED_MALE = 0x8B7745B99260A055ull;
constexpr uint64_t GET_PED_RELATIONSHIP_GROUP_HASH = 0x9D26A0FB82422FB7ull;
constexpr uint64_t GET_PERSCHAR_INDEX_FROM_PED_INDEX = 0xC2AFEF69CD5E1C47ull;
constexpr uint64_t GET_PERSCHAR_CHARACTER_HASH = 0xE14D40F7F7B2B95Dull;
constexpr uint64_t SET_BLOCKING_OF_NON_TEMPORARY_EVENTS = 0x9268240B607556B2ull;
constexpr uint64_t SET_PED_KEEP_TASK = 0xF043FD1068E2C789ull;
constexpr uint64_t TASK_HANDS_UP = 0x865806EF0D154CE6ull;
constexpr uint64_t TASK_FLEE_PED = 0x9202831602BAE8A5ull;
constexpr uint64_t TASK_COMBAT_PED = 0xF8453B7B0E991B7Bull;
constexpr uint64_t TASK_STAND_STILL = 0x126CE6A66E641EC1ull;
constexpr uint64_t TASK_FOLLOW_TO_OFFSET_OF_ENTITY = 0xCA847381CFB51BD1ull;
constexpr uint64_t TASK_LEAVE_ANY_VEHICLE = 0xC090DDB8AFB2AB20ull;
constexpr uint64_t TASK_START_SCENARIO_IN_PLACE_HASH = 0xEDD6EAB0ADB4ABC9ull;
constexpr uint64_t IS_PED_USING_ANY_SCENARIO = 0x7F07AEBCA854B5CFull;
constexpr uint64_t PED_HAS_USE_SCENARIO_TASK = 0x37863328D6A1C331ull;
constexpr uint64_t GET_PED_IN_VEHICLE_SEAT = 0x8F49AC9944BF22DDull;
constexpr uint64_t HAS_PED_GOT_WEAPON = 0x770BD74372134FD0ull;
constexpr uint64_t IS_WEAPON_VALID = 0xA30CCB4C6C838EE9ull;
constexpr uint64_t REMOVE_PED_WEAPONS_OF_TYPE = 0xEA2BB98924C11E6Cull;  // unnamed in natives.h; Kerosene's name for it
constexpr uint64_t GET_PED_MONEY = 0x45784518C096EBA4ull;
constexpr uint64_t SET_PED_MONEY = 0x797B3E4A563769F1ull;
constexpr uint64_t SET_ENTITY_AS_MISSION_ENTITY = 0xF7D1A79123E63D77ull;
constexpr uint64_t DELETE_PED = 0x066C9A3A33F10EBFull;
constexpr uint64_t SET_ENTITY_AS_NO_LONGER_NEEDED = 0xE9D4698BB68E2D07ull;
constexpr uint64_t CUFF_PED = 0x69182E8B867EFC85ull;
constexpr uint64_t UNCUFF_PED = 0x707803B098BF90D3ull;
constexpr uint64_t IS_PED_CUFFED = 0x436EF97A8B1AA64Cull;
}  // namespace id

// ---- who they are
// The entity you aim at, written to a 16-byte cell. In game (Kerosene's aimed ped).
inline bool GET_ENTITY_PLAYER_IS_FREE_AIMING_AT(int player, Entity* out) {
    alignas(16) uint64_t cell[2] = {};
    const bool r = call<bool>(id::GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, player, reinterpret_cast<uint64_t>(cell));
    out->a = cell[0];
    out->b = cell[1];
    return r;
}
inline uint32_t GET_ENTITY_POPULATION_TYPE(Entity e) { return call<uint32_t>(id::GET_ENTITY_POPULATION_TYPE, e); }  // in game
inline bool IS_PED_IN_ANY_VEHICLE(Entity p) { return call<bool>(id::IS_PED_IN_ANY_VEHICLE, p, false, false, false); }  // in game
inline bool IS_PED_HUMAN(Entity p) { return call<bool>(id::IS_PED_HUMAN, p); }                                        // in game
inline bool IS_PED_MALE(Entity p) { return call<bool>(id::IS_PED_MALE, p); }  // Kerosene (the wardrobe's body)
// The side a person was made on. Police are on kCops, read in game (Kerosene's research/bodyguards/POLICE.md).
inline uint32_t GET_PED_RELATIONSHIP_GROUP_HASH(Entity p) { return call<uint32_t>(id::GET_PED_RELATIONSHIP_GROUP_HASH, p); }
constexpr uint32_t kCops = 0xA49E591Cu;
// The story character a person is, 0 for anyone else, asked as Kerosene's Play as NPC asks it: the game's record of the
// person first, then whose it is. In game.
inline uint32_t STORY_CHARACTER_OF(Entity p) {
    const Entity record = call<Entity>(id::GET_PERSCHAR_INDEX_FROM_PED_INDEX, p);
    return record.valid() ? call<uint32_t>(id::GET_PERSCHAR_CHARACTER_HASH, record) : 0;
}

// ---- what they do
inline void SET_BLOCKING_OF_NON_TEMPORARY_EVENTS(Entity p, bool on) { call<void>(id::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, p, on); }  // in game
inline void SET_PED_KEEP_TASK(Entity p, bool on) { call<void>(id::SET_PED_KEEP_TASK, p, on); }  // in game
inline void TASK_HANDS_UP(Entity p, int ms, Entity facing) { call<void>(id::TASK_HANDS_UP, p, ms, facing, -1, 0); }  // in game (NPC page)
inline void TASK_FLEE_PED(Entity p, Entity from) { call<void>(id::TASK_FLEE_PED, p, from, 0, 0); }                    // in game (NPC page)
inline void TASK_COMBAT_PED(Entity p, Entity with) { call<void>(id::TASK_COMBAT_PED, p, with, 0u, 0, 0, 0); }         // in game (NPC page)
inline void TASK_STAND_STILL(Entity p, int ms) { call<void>(id::TASK_STAND_STILL, p, ms); }  // Kerosene (NPC page; bodyguards: -1)
// Follow at an offset in the leader's frame, pace 1 walk, 2 run, 3 sprint. In game (bodyguards).
inline void TASK_FOLLOW_TO_OFFSET_OF_ENTITY(Entity p, Entity leader, Vec3 off, float pace) {
    call<void>(id::TASK_FOLLOW_TO_OFFSET_OF_ENTITY, p, leader, off, pace, -1, 0.75f, true, false, false, false, false);
}
inline void TASK_LEAVE_ANY_VEHICLE(Entity p) { call<void>(id::TASK_LEAVE_ANY_VEHICLE, p, 0, 0); }  // in game (bodyguards get out)
// One of the game's scenario animations, where they stand, until their tasks are cleared. In game (Animations page).
inline void TASK_START_SCENARIO_IN_PLACE_HASH(Entity p, uint32_t scenario) {
    call<void>(id::TASK_START_SCENARIO_IN_PLACE_HASH, p, scenario, -1, true, 0u, -1.0f, false);
}
// Whether they play one, or are about to (the task is there before the animation). In game (Kerosene's lab asks both).
inline bool IN_SCENARIO(Entity p) {
    return call<bool>(id::PED_HAS_USE_SCENARIO_TASK, p) || call<bool>(id::IS_PED_USING_ANY_SCENARIO, p, false);
}
inline void END_SCENARIO(Entity p) { call<void>(id::CLEAR_PED_TASKS, p, true, false); }  // as that page's Stop Animation
inline Entity GET_PED_IN_VEHICLE_SEAT(Entity v, int seat) { return call<Entity>(id::GET_PED_IN_VEHICLE_SEAT, v, seat); }  // in game

// ---- what they carry
inline bool HAS_PED_GOT_WEAPON(Entity p, uint32_t w) { return call<bool>(id::HAS_PED_GOT_WEAPON, p, w, 0, false); }  // in game (on you)
inline bool IS_WEAPON_VALID(uint32_t w) { return call<bool>(id::IS_WEAPON_VALID, w); }                                // in game
// Takes away (not dropped, not stored) the first weapon on the body of a carry class: 1 melee, 2 handguns, 3 long guns.
// natives.h lists a third argument nobody has named: 0 is passed for it. Kerosene's Loadouts, in game on you, leave it
// out, so what it reads there is whatever the cell held.
inline void REMOVE_PED_WEAPONS_OF_TYPE(Entity p, int carryClass) {
    call<void>(id::REMOVE_PED_WEAPONS_OF_TYPE, p, carryClass, uint64_t(0));
}
// A person's own 16-bit cash, apart from your wallet. In game (Kerosene's lab, on you).
inline int GET_PED_MONEY(Entity p) { return int(call<uint32_t>(id::GET_PED_MONEY, p) & 0xFFFFu); }
inline void SET_PED_MONEY(Entity p, int v) { call<void>(id::SET_PED_MONEY, p, v); }

// ---- taken into custody: out of the world the way Kerosene's Clear Area and Delete do it. In game.
inline void DELETE_PED(Entity p) {
    call<void>(id::SET_ENTITY_AS_MISSION_ENTITY, p, true, true);
    alignas(16) uint64_t ref[2] = {p.a, p.b};  // the address of a reference, which the game clears
    call<void>(id::DELETE_PED, reinterpret_cast<uint64_t>(ref));
}
// Gives back one the game kept: made a mission's for the above, they would never stream out. As Kerosene gives back a
// person it borrowed (also the address of a reference).
inline void SET_ENTITY_AS_NO_LONGER_NEEDED(Entity p) {
    alignas(16) uint64_t ref[2] = {p.a, p.b};
    call<void>(id::SET_ENTITY_AS_NO_LONGER_NEEDED, reinterpret_cast<uint64_t>(ref));
}

// ---- nobody yet: only with the Handcuffs row on, which starts off
inline void CUFF_PED(Entity p) { call<void>(id::CUFF_PED, p); }
inline void UNCUFF_PED(Entity p) { call<void>(id::UNCUFF_PED, p); }
inline bool IS_PED_CUFFED(Entity p) { return call<bool>(id::IS_PED_CUFFED, p); }

// A native no one has seen work on a street's person in this game build: never called, or only on you. Kerosene catches a
// fault inside an addon's tick and goes on; what is left then is `in`, still set, and this copy of the addon never calls
// the native again (faulted(), asked at the start of the next tick). That is all it can do: a call that comes back and makes the game
// fault later, on another of its threads, is not seen here and ends the game.
struct Untried {
    const char* what;
    int act;  // the row that can't be used without it, or -1: the stop goes on without
    volatile bool in = false;
    bool missing = false;  // not in this game build (checkNatives)
    bool bad = false;      // it faulted: for as long as this copy is loaded
    Untried(const char* w, int row) : what(w), act(row) {}
    bool off() const { return missing || bad; }
    template <typename F>
    bool run(F&& f) {
        if (off()) return false;
        in = true;
        f();
        in = false;
        return true;
    }
    bool faulted() {
        if (!in) return false;
        in = false;
        bad = true;
        return true;
    }
};
}  // namespace pn
