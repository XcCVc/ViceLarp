// What GG Police makes up about a person (name, age, record, what else is in their pockets) and how it names their real
// weapons. No native is called here: the same person always gives the same answer, because it is worked out from who
// they are in the game (the entity's reference and its model), not remembered and not rolled again.
#pragma once
#include <cstdint>
#include <cstdio>

#include "gg_natives.h"

namespace person {
// ---- weapons
struct WeaponName {
    uint32_t hash;
    const char* name;
};
constexpr WeaponName kWeapons[] = {
#include "police_weapons.inc"
};
constexpr int kWeaponCount = int(sizeof kWeapons / sizeof kWeapons[0]);

enum class Arm : uint8_t { None, Handgun, LongGun, Melee, Thrown };
// What the game says a weapon is (GET_WEAPONTYPE_GROUP: the hash of GROUP_...). None: a tool, or a group not known.
constexpr Arm armOf(uint32_t group) {
    using gg::n::joaat;
    if (group == joaat("GROUP_PISTOL") || group == joaat("GROUP_REVOLVER")) return Arm::Handgun;
    if (group == joaat("GROUP_SMG") || group == joaat("GROUP_RIFLE") || group == joaat("GROUP_REPEATER") || group == joaat("GROUP_MG") ||
        group == joaat("GROUP_SHOTGUN") || group == joaat("GROUP_SNIPER") || group == joaat("GROUP_HEAVY"))
        return Arm::LongGun;
    if (group == joaat("GROUP_MELEE")) return Arm::Melee;
    if (group == joaat("GROUP_THROWN")) return Arm::Thrown;
    return Arm::None;
}
constexpr bool isGun(Arm a) { return a == Arm::Handgun || a == Arm::LongGun; }

// ---- people
enum Thing : uint8_t { kDrugs = 1, kKnife = 2, kStolen = 4 };
struct Facts {
    const char* first = "";
    const char* last = "";
    int age = 0;
    uint8_t things = 0;
    const char* wantedFor = nullptr;  // null: a clean record
    const char* drugs = "";           // what kDrugs is, and what kStolen is
    const char* stolen = "";
};

constexpr uint64_t mix(uint64_t x) {  // splitmix64's last step: every bit of the answer hangs on every bit asked
    x += 0x9E3779B97F4A7C15ull;
    x = (x ^ (x >> 30)) * 0xBF58476D1CE4E5B9ull;
    x = (x ^ (x >> 27)) * 0x94D049BB133111EBull;
    return x ^ (x >> 31);
}
// One of n, from a person's number and what is asked (`q`).
constexpr uint32_t pick(uint64_t who, uint32_t q, uint32_t n) { return uint32_t(mix(who ^ (uint64_t(q) << 48)) % n); }
constexpr uint64_t numberOf(const gg::Entity& e, uint64_t model) { return mix(mix(e.a) ^ (mix(e.b) << 1) ^ model); }

inline Facts factsOf(uint64_t who, bool male) {
    static const char* const men[] = {"Aaron", "Andre", "Ben", "Carlos", "Cole", "Darren", "Dmitri", "Elias", "Felix", "Gavin", "Hugo", "Isaac",
                                      "Jorge", "Kevin", "Leon", "Marcus", "Nate", "Omar", "Pete", "Ray", "Sam", "Theo", "Victor", "Wes"};
    static const char* const women[] = {"Alma", "Bianca", "Carla", "Dana", "Elena", "Faye", "Gina", "Hannah", "Ines", "Joy", "Keisha", "Lena",
                                        "Mara", "Nadia", "Olive", "Paula", "Quinn", "Rosa", "Sofia", "Tara", "Uma", "Vera", "Wendy", "Zoe"};
    static const char* const lasts[] = {"Abbott", "Banks", "Calder", "Delgado", "Estes", "Farrow", "Gaines", "Hollis", "Ibarra", "Jessup",
                                        "Keller", "Lomax", "Marsh", "Nolan", "Ortega", "Pruitt", "Quiroz", "Reyes", "Salazar", "Tate",
                                        "Underhill", "Vance", "Weller", "Yates", "Zamora", "Boone", "Crane", "Dorsey", "Fuentes", "Hale"};
    static const char* const why[] = {"missed court", "theft", "assault", "a stolen car", "unpaid fines", "a break-in"};
    static const char* const drugs[] = {"unlabelled pills", "3 bags of powder", "a bag of weed", "a strange vial"};
    static const char* const stolen[] = {"2 stolen wallets", "a stolen watch", "4 stolen phones", "a stolen card"};
    const auto of = [&](const auto& list, uint32_t q) { return list[pick(who, q, uint32_t(sizeof list / sizeof list[0]))]; };
    Facts f;
    f.first = male ? of(men, 1) : of(women, 1);
    f.last = of(lasts, 2);
    f.age = 18 + int(pick(who, 3, 27)) + int(pick(who, 4, 27));
    if (pick(who, 5, 100) < 16) f.things |= kDrugs;
    if (pick(who, 6, 100) < 12) f.things |= kKnife;
    if (pick(who, 7, 100) < 9) f.things |= kStolen;
    if (pick(who, 8, 100) < 14) f.wantedFor = of(why, 9);
    f.drugs = of(drugs, 10);
    f.stolen = of(stolen, 11);
    return f;
}

// ---- how they take a stop: the shares shown in the menu, of a hundred
struct Mood {
    const char* name;
    int run;   // of everyone
    int draw;  // of those who carry a gun
};
constexpr Mood kMoods[] = {
    {"Calm: all comply", 0, 0},
    {"Normal: 15% run, 20% draw", 15, 20},
    {"Rough: 35% run, 50% draw", 35, 50},
};
constexpr int kMoodCount = int(sizeof kMoods / sizeof kMoods[0]);
enum class Reaction { Comply, Run, Draw };
// `time` tells one stop from the next, so the same person need not always do the same.
constexpr Reaction reactionOf(uint64_t who, uint32_t time, const Mood& m, bool armed) {
    if (armed && int(pick(mix(who) + time, 20, 100)) < m.draw) return Reaction::Draw;
    if (int(pick(mix(who) + time, 21, 100)) < m.run) return Reaction::Run;
    return Reaction::Comply;
}
}  // namespace person
