// Stops: the people GG Police has stopped, up to four at once, each a small state machine, and what you do with them.
// Part of gg_police.cpp, inside its namespace: Kerosene's fiber only.
//
//   GettingOut -> Held -> (search, ID, take the gun: they stay Held) -> let go, warned, fined or sent off: forgotten
//                  |  ^
//                  v  | shouted at again
//          Running or Fighting (the share the menu says)
//                Held -> Cuffed <-> Led -> InCar -> Leaving (handed over) -> gone
// (Cuffed is under arrest: in handcuffs only with that row on, else with their hands up.)
//
// Every way out of it is one of three:
//   letGo()     they are there: all that was done to them is undone (cuffs, flags, tasks), they go their way;
//   takeAway()  handed over: they leave the world as with Kerosene's Delete (one the game keeps is let go);
//   drop()      they are not there any more (dead, removed, streamed out, the reference names someone else) or not the
//               street's any more (a mission took them over): only forgotten, never touched.
// there() is asked before every use of a person kept from an earlier frame.

// The game's scenario animations for you, by the hash Kerosene's list has beside these names (src/animations_data.inc).
constexpr uint32_t kInspect = 0xA1784D18u;   // Stand Inspect (Female, Male)
constexpr uint32_t kNotebook = 0x34609DACu;  // Write Notebook (Female, Male)
constexpr uint32_t kPhone = 0x924F0761u;     // Stand Cellphone (Female, Male) #1
constexpr uint32_t kGuard = 0x797321EBu;     // Police Guard (Female, Male)

struct Task {  // what an act takes of you
    double secs;
    uint32_t scenario;
    sound::Kind starts;
};
Task taskOf(Act a) {
    switch (a) {
    case aSearch: return {4.0, kInspect, sound::kStart};
    case aCheckId: return {3.0, kPhone, sound::kRadio};
    case aTakeGun: return {1.8, kInspect, sound::kStart};
    case aArrest: return {2.0, kInspect, sound::kStart};
    case aFine: return {3.5, kNotebook, sound::kStart};
    default: return {2.0, kGuard, sound::kStart};  // aWarn
    }
}

constexpr int kMaxStops = 4, kMaxArms = 6;
constexpr double kHoldSecs = 120.0, kCuffedSecs = 600.0, kHoldRenew = 9.0, kReactSecs = 0.7, kGetOutSecs = 8.0, kChaseSecs = 90.0,
                 kFightSecs = 120.0, kLeavingSecs = 30.0, kLookEvery = 0.25;
constexpr int kHandsUpMs = 10000;
constexpr float kStopReach = 8.f, kAimReach = 25.f, kPromptReach = 4.f, kWorkReach = 3.f, kWalkedOff = 5.f, kLetGo = 30.f,
                kLeftBehind = 60.f, kGotAway = 150.f, kCaught = 10.f, kVehicleReach = 8.f, kDriverReach = 6.f, kLeavingFar = 25.f,
                kBackInCar = 12.f, kStanding = 1.f;  // m/s: a vehicle slower than this stands still

enum class Step : uint8_t { None, GettingOut, Held, Running, Fighting, Cuffed, Led, InCar, Leaving };
struct Stop {
    Entity who;
    uint64_t model = 0, number = 0;
    Step step = Step::None;
    person::Facts is;
    double until = 0.0, renew = 0.0;
    double reactAt = 0.0;    // when they make up their mind; 0: they have
    bool cuffed = false;     // CUFF_PED was called: UNCUFF_PED undoes it
    bool loose = false;      // ... but the game says they aren't: hands up instead
    bool kept = false;       // made a mission's to be taken away, and not gone: to be given back
    double cuffAsk = 0.0;    // when to ask the game that; 0: no more
    bool searched = false, idSeen = false, suspect = false;
    bool found = false;      // counted as a find
    bool disarmed = false;   // a gun was taken off them: still a reason to arrest
    int scan = -1;           // the next weapon to ask the game about; -1: all asked
    int armCount = 0;
    uint16_t arms[kMaxArms] = {};  // rows of g_arms: what they carry
    int money = 0;
    Entity car;              // the vehicle they were told out of
    uint64_t carModel = 0;   // ... and its model: the handle is only trusted while it names that
    Entity ride;             // the vehicle they were put in
    int blip = 0;            // on one who runs
    int pace = 0;
    uint32_t shouts = 0;
    bool any() const { return step != Step::None; }
};
Stop g_stops[kMaxStops];
uint32_t g_stopTimes = 0;  // stops ever made: tells one from the next when they make up their mind

struct Score {
    int stops = 0, finds = 0, arrests = 0, guns = 0;
} g_score;  // of the shift; the last one's until the next begins
char g_lastStop[160] = "Nobody yet";

// Your own hands: one thing at a time, broken off when you walk away, the person goes or play stops.
struct Work {
    Act act = kActs;
    int stop = -1;
    double until = 0.0, look = 0.0;
    int tries = 0;
    bool on() const { return stop >= 0; }
} g_work;
// Your animation: a scenario the game plays until it is ended. It is ended only while it is still the one started here:
// you were seen in one every frame since, and the game was playable throughout (work() forgets it when it isn't). Which
// one can't be asked: the native that would tell has never been called here.
Entity g_posing;  // you, while it may still play
double g_poseAt = 0.0;
bool g_poseSeen = false;
constexpr double kPoseStarts = 1.0;  // how long it may take to be seen

// What this game build has of the natives a stop can do without (checkNatives); what it can't do without greys rows.
struct Can {
    bool aim, model, male, cops, combat, flee, stand, pose, heading, footing, drivers, putIn, lastVehicle, blips;
} g_can{};
pn::Untried g_cuff("CUFF_PED", -1), g_uncuff("UNCUFF_PED", -1), g_isCuffed("IS_PED_CUFFED", -1), g_askArms("HAS_PED_GOT_WEAPON", aTakeGun),
    g_takeArms("_REMOVE_PED_WEAPONS_OF_TYPE", aTakeGun), g_askMoney("GET_PED_MONEY", -1), g_setMoney("SET_PED_MONEY", -1),
    g_custody("DELETE_PED", aHandOver);
pn::Untried* const kUntried[] = {&g_cuff, &g_uncuff, &g_isCuffed, &g_askArms, &g_takeArms, &g_askMoney, &g_setMoney, &g_custody};

// ---- the weapons this game has, asked once as duty starts, a few a frame
struct ArmRow {
    uint16_t row;
    person::Arm is;
};
ArmRow g_arms[person::kWeaponCount];
int g_armRows = 0, g_armNext = 0;
bool armsReady() { return g_askArms.off() || g_armNext >= person::kWeaponCount; }
void readArms(int count) {
    for (; count > 0 && g_armNext < person::kWeaponCount; --count, ++g_armNext) {
        const uint32_t w = person::kWeapons[g_armNext].hash;
        if (!pn::IS_WEAPON_VALID(w)) continue;
        const person::Arm is = person::armOf(n::GET_WEAPONTYPE_GROUP(w));
        if (is != person::Arm::None) g_arms[g_armRows++] = ArmRow{uint16_t(g_armNext), is};
    }
}
person::Arm armIs(const Stop& s, int i) { return g_arms[s.arms[i]].is; }
uint32_t armHash(const Stop& s, int i) { return person::kWeapons[g_arms[s.arms[i]].row].hash; }
int gunsOn(const Stop& s) {
    int k = 0;
    for (int i = 0; i < s.armCount; ++i) k += person::isGun(armIs(s, i));
    return k;
}
bool has(const Stop& s, uint32_t weapon) {
    bool yes = false;
    g_askArms.run([&] { yes = pn::HAS_PED_GOT_WEAPON(s.who, weapon); });
    return yes;
}
void beginScan(Stop& s) {
    s.scan = g_askArms.off() ? -1 : 0;
    s.armCount = 0;
}
// Asks the game about `count` more weapons of theirs. The caller has asked there().
void scan(Stop& s, int count) {
    if (s.scan < 0 || !armsReady()) return;
    for (; count > 0 && s.scan < g_armRows && !g_askArms.off(); --count, ++s.scan)
        if (s.armCount < kMaxArms && has(s, person::kWeapons[g_arms[s.scan].row].hash)) s.arms[s.armCount++] = uint16_t(s.scan);
    if (s.scan >= g_armRows || g_askArms.off()) s.scan = -1;
}

// ---- words
struct Line {  // a line built up piece by piece, cut at its end
    char* at;
    size_t left;
    bool empty = true;
    Line(char* out, size_t cap) : at(out), left(cap) { *out = '\0'; }
    void add(const char* fmt, ...) {
        if (left < 2) return;
        va_list ap;
        va_start(ap, fmt);
        const int k = vsnprintf(at, left, fmt, ap);
        va_end(ap);
        if (k <= 0) return;
        const size_t step = std::min(size_t(k), left - 1);
        at += step;
        left -= step;
        empty = false;
    }
    const char* comma() const { return empty ? "" : ", "; }
};
bool illegal(const Stop& s) { return s.is.things != 0 || gunsOn(s) > 0; }
bool reasonFor(const Stop& s) { return s.suspect || s.disarmed || (s.idSeen && s.is.wantedFor) || (s.searched && illegal(s)); }
// What the search found, as a short list: guns first, then the rest, their money last.
void foundLine(const Stop& s, Line* l) {
    for (int pass = 0; pass < 2; ++pass)
        for (int i = 0; i < s.armCount; ++i)
            if (person::isGun(armIs(s, i)) == (pass == 0)) l->add("%s%s", l->comma(), person::kWeapons[g_arms[s.arms[i]].row].name);
    if (s.is.things & person::kDrugs) l->add("%s%s", l->comma(), s.is.drugs);
    if (s.is.things & person::kKnife) l->add("%sa knife", l->comma());
    if (s.is.things & person::kStolen) l->add("%s%s", l->comma(), s.is.stolen);
    if (l->empty) l->add("nothing");
    if (s.money > 0) l->add(", $%d", s.money);
}
void describe(const Stop& s, char* out, size_t cap) {
    Line l(out, cap);
    if (s.idSeen) l.add("%s %s, %d, %s%s", s.is.first, s.is.last, s.is.age, s.is.wantedFor ? "WANTED: " : "clean", s.is.wantedFor ? s.is.wantedFor : "");
    else l.add(s.suspect ? "The suspect" : "Not identified");
    if (s.searched) {
        char found[120];
        Line f(found, sizeof found);
        foundLine(s, &f);
        l.add(". Found: %s", found);
    }
}
void scoreLine(Line* l) {
    const auto n = [](int k) { return k == 1 ? "" : "s"; };
    l->add("%d stop%s, %d find%s, %d arrest%s, %d gun%s taken", g_score.stops, n(g_score.stops), g_score.finds, n(g_score.finds), g_score.arrests,
           n(g_score.arrests), g_score.guns, n(g_score.guns));
}
void keepAsLast(const Stop& s) { describe(s, g_lastStop, sizeof g_lastStop); }

// ---- people
Stop* stopOf(const Entity& e) {
    for (Stop& s : g_stops)
        if (s.any() && s.who == e) return &s;
    return nullptr;
}
int stopCount() {
    int k = 0;
    for (const Stop& s : g_stops) k += s.any();
    return k;
}
// Only the street's own people (population types 1 to 5, as Kerosene's Play as NPC allows): 7 is a story mission's cast,
// 8 a scene the game runs.
bool ofTheStreet(const Entity& e) {
    const uint32_t type = pn::GET_ENTITY_POPULATION_TYPE(e);
    return type >= 1 && type <= 5;
}
// Still who `e` was: alive, not a player, the same model behind the reference.
bool sameOne(const Entity& e, uint64_t model) { return isPerson(e) && (!g_can.model || n::GET_ENTITY_MODEL(e) == model); }
// ... and still the street's. One a mission or a scene took over since is its own, and nothing more is done to them.
bool stillThem(const Entity& e, uint64_t model) { return sameOne(e, model) && ofTheStreet(e) && !pn::STORY_CHARACTER_OF(e); }
bool there(const Stop& s) { return stillThem(s.who, s.model); }

bool workingOn(const Stop& s) { return g_work.on() && &g_stops[g_work.stop] == &s; }
void endWork() {
    g_work = Work{};  // g_posing stays: standUp() ends the animation when it may
}
// Whether you are still in it. One you left, or that never came, is forgotten.
bool stillPosing(const Entity& p) {
    if (!g_posing.valid()) return false;
    const bool in = g_posing == p && pn::IN_SCENARIO(p);  // (not the character you switched to since)
    if (in) g_poseSeen = true;
    else if (g_posing != p || g_poseSeen || g_clock - g_poseAt > kPoseStarts) g_posing = Entity{};
    return in;
}
void standUp(const Entity& p) {
    if (g_work.on() || !stillPosing(p)) return;
    g_posing = Entity{};
    pn::END_SCENARIO(p);
}
void drop(Stop& s) {
    if (workingOn(s)) endWork();
    removeBlip(&s.blip);
    s = Stop{};
}
void setHeld(const Entity& e, bool on) {
    pn::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS(e, on);
    pn::SET_PED_KEEP_TASK(e, on);
}
void stayPut(const Stop& s, const Entity& p) {  // in handcuffs: they stand; else (or if those are loose) hands up
    if (s.cuffed && !s.loose && g_can.stand) pn::TASK_STAND_STILL(s.who, -1);
    else pn::TASK_HANDS_UP(s.who, kHandsUpMs, p);
}
void uncuff(Stop& s) {
    if (!s.cuffed) return;
    const Entity e = s.who;
    g_uncuff.run([&] { pn::UNCUFF_PED(e); });
    s.cuffed = s.loose = false;
    s.cuffAsk = 0.0;
}
// Everything done to them undone; `from` valid: they run off from it. One kept is a mission's by our own doing.
void letGo(Stop& s, const Entity& from = Entity{}) {
    if (s.kept ? sameOne(s.who, s.model) : there(s)) {
        const Entity e = s.who;
        const bool riding = s.step == Step::InCar && pn::IS_PED_IN_ANY_VEHICLE(e);
        uncuff(s);
        setHeld(e, false);
        n::CLEAR_PED_TASKS(e);
        if (riding) pn::TASK_LEAVE_ANY_VEHICLE(e);
        else if (from.valid() && g_can.flee) pn::TASK_FLEE_PED(e, from);
        else if (s.car.valid() && g_can.drivers && exists(s.car) && n::IS_ENTITY_A_VEHICLE(s.car) &&
                 n::GET_ENTITY_MODEL(s.car) == s.carModel && !n::IS_ENTITY_DEAD(s.car) &&
                 distTo(s.car, n::GET_ENTITY_COORDS(e)) < kBackInCar && !pn::IS_PED_IN_ANY_VEHICLE(e) && n::IS_VEHICLE_SEAT_FREE(s.car, -1))
            n::SET_PED_INTO_VEHICLE(e, s.car, -1);  // back in the vehicle they were told out of
        if (s.kept) pn::SET_ENTITY_AS_NO_LONGER_NEEDED(e);
    }
    drop(s);
}
void letAllGo() {
    for (Stop& s : g_stops)
        if (s.any()) letGo(s);
}
// Handed over: out of the world. One the game keeps is let go and given back instead (after a fault: by giveBack).
void takeAway(Stop& s) {
    if (!there(s)) return drop(s);
    if (g_custody.off()) return letGo(s);
    s.kept = true;
    noteLeft();
    g_custody.run([&] { pn::DELETE_PED(s.who); });
    if (n::DOES_ENTITY_EXIST(s.who)) letGo(s);
    else drop(s);
}
bool anyKept() { return std::any_of(g_stops, g_stops + kMaxStops, [](const Stop& s) { return s.kept; }); }
void giveBack() {
    for (Stop& s : g_stops)
        if (s.kept) letGo(s), notify("the game kept them: let go");
}

// Why `e` is left alone, or nullptr. A vehicle around them is asked apart.
const char* leftAlone(const Entity& e, const Entity& p) {
    if (!e.valid() || e == p || !n::DOES_ENTITY_EXIST(e) || !n::IS_ENTITY_A_PED(e)) return "that's not a person";
    if (n::IS_PED_A_PLAYER(e)) return "that's a player";
    if (!pn::IS_PED_HUMAN(e)) return "that's an animal";  // animals are peds too
    if (n::IS_ENTITY_DEAD(e)) return "they're dead";
    if (!ofTheStreet(e)) return "they're part of a mission or scene: left alone";
    if (pn::STORY_CHARACTER_OF(e)) return "that's a story character: left alone";
    if (g_can.cops && pn::GET_PED_RELATIONSHIP_GROUP_HASH(e) == pn::kCops) return "that's a fellow officer";
    return nullptr;
}
const char* cantStopOnFoot(const Entity& e, const Entity& p) {
    if (const char* why = leftAlone(e, p)) return why;
    return pn::IS_PED_IN_ANY_VEHICLE(e) ? "they're in a vehicle" : nullptr;
}
// Why the person in a vehicle can't be told out of it; *car is that vehicle. Only one that stands still: nothing that
// makes a driver pull over is known to work, and a person told out of a moving one jumps.
const char* cantTellOut(const Entity& e, const Entity& p, Entity* car) {
    if (const char* why = leftAlone(e, p)) return why;
    if (!g_can.drivers) return "they're in a vehicle";
    *car = n::GET_VEHICLE_PED_IS_USING(e, false);
    if (!exists(*car) || !n::IS_ENTITY_A_VEHICLE(*car)) return "they're in a vehicle";
    if (pn::IS_PED_IN_ANY_VEHICLE(p) && n::GET_VEHICLE_PED_IS_USING(p, false) == *car) return "they're riding with you";
    if (n::GET_ENTITY_SPEED(*car) > kStanding) return "their vehicle is moving: wait until it stands still";
    if (n::IS_ENTITY_IN_AIR(*car)) return "they're in the air";
    return nullptr;
}

// ---- a stop begins
void startStop(const Entity& e, const Entity& p, const Entity& car, bool suspect) {
    Stop* s = nullptr;
    for (Stop& x : g_stops)
        if (!x.any() && !s) s = &x;
    if (!s) return notify("you have four people stopped: let one go first");
    *s = Stop{};
    s->who = e;
    s->model = g_can.model ? n::GET_ENTITY_MODEL(e) : 0;
    s->number = person::numberOf(e, s->model);
    s->is = person::factsOf(s->number, !g_can.male || pn::IS_PED_MALE(e));
    s->suspect = suspect;
    if (suspect && !s->is.wantedFor) s->is.wantedFor = "dispatch's call";
    beginScan(*s);
    ++g_stopTimes;
    ++g_score.stops;
    s->step = car.valid() ? Step::GettingOut : Step::Held;
    noteLeft();  // before anything is done to them
    setHeld(e, true);
    if (car.valid()) {
        s->car = car;
        s->carModel = n::GET_ENTITY_MODEL(car);
        s->until = g_clock + kGetOutSecs;
        pn::TASK_LEAVE_ANY_VEHICLE(e);
    } else {
        s->until = g_clock + kHoldSecs;
        s->renew = g_clock + kHoldRenew;
        s->reactAt = suspect ? 0.0 : g_clock + kReactSecs;
        pn::TASK_HANDS_UP(e, kHandsUpMs, p);
    }
    sound::play(sound::kStop);
    keepAsLast(*s);
    if (suspect) notify("the suspect is stopped. Dispatch wants them: cuff and arrest them");
    else notify(car.valid() ? "out of the vehicle!" : "stopped: hands up");
}
// They give up again: hands up, their mind made up.
void surrender(Stop& s, const Entity& p) {
    n::CLEAR_PED_TASKS(s.who);
    pn::TASK_HANDS_UP(s.who, kHandsUpMs, p);
    removeBlip(&s.blip);
    s.step = Step::Held;
    s.reactAt = 0.0;
    s.until = g_clock + kHoldSecs;
    s.renew = g_clock + kHoldRenew;
    notify("they give up: hands up");
}
void shout(Stop& s, const Entity& p) {
    if (!there(s)) return drop(s), notify("they're gone");
    const float d = distTo(s.who, n::GET_ENTITY_COORDS(p));
    if (d > kAimReach) return notify("too far to hear you: get within 25 m");
    sound::play(sound::kStop);
    ++s.shouts;
    // Caught up with, a runner always stops. Farther off, or with a gun out, every other shout works.
    if ((s.step == Step::Running && d <= kCaught) || person::pick(s.number + s.shouts, 30, 100) < 50) return surrender(s, p);
    notify(s.step == Step::Running ? "they keep running: get closer" : "they won't drop it");
}
// They make up their mind: the menu's shares (person::kMoods).
void react(Stop& s, const Entity& p) {
    s.reactAt = 0.0;
    const person::Reaction r = person::reactionOf(s.number, g_stopTimes, person::kMoods[picked(pMood)], gunsOn(s) > 0);
    if (r == person::Reaction::Draw && g_can.combat) {
        if (workingOn(s)) endWork();
        s.step = Step::Fighting;
        s.until = g_clock + kFightSecs;
        pn::TASK_COMBAT_PED(s.who, p);
        sound::play(sound::kGun);
        notify("they have a gun out! Shout again, or defend yourself");
    } else if (r != person::Reaction::Comply && g_can.flee) {
        if (workingOn(s)) endWork();
        s.step = Step::Running;
        s.until = g_clock + kChaseSecs;
        pn::TASK_FLEE_PED(s.who, p);
        if (g_can.blips) s.blip = n::BLIP_ADD_FOR_COORDS(kSuspectStyle, n::GET_ENTITY_COORDS(s.who));
        notify("they're running! Catch up and shout again");
    }
}

// ---- who a press is about
// Whom you aim at: a person, or the driver of the vehicle you aim at.
Entity aimedPerson() {
    Entity a;
    if (!g_can.aim || !pn::GET_ENTITY_PLAYER_IS_FREE_AIMING_AT(n::GET_PLAYER_INDEX(), &a) || !a.valid() || !n::DOES_ENTITY_EXIST(a)) return Entity{};
    if (n::IS_ENTITY_A_PED(a)) return a;
    if (!g_can.drivers || !n::IS_ENTITY_A_VEHICLE(a)) return Entity{};
    const Entity d = pn::GET_PED_IN_VEHICLE_SEAT(a, -1);
    return exists(d) && n::IS_ENTITY_A_PED(d) ? d : Entity{};
}
// The nearest person on foot who can be stopped, within `reach`.
Entity nearestFree(const Entity& p, const Vec3& at, float reach) {
    Entity list[kNearbyMax], best;
    const int k = nearby(p, list);
    for (int i = 0; i < k; ++i) {
        // How far first: it is one native, the rest is eight.
        if (stopOf(list[i]) || !n::DOES_ENTITY_EXIST(list[i])) continue;
        const float d = distTo(list[i], at);
        if (d > reach || cantStopOnFoot(list[i], p)) continue;
        reach = d;
        best = list[i];
    }
    return best;
}
// The driver of the nearest vehicle that stands still.
Entity nearestDriver(const Entity& p, const Vec3& at, float reach) {
    Entity list[kNearbyMax], best;
    if (!g_can.drivers) return best;
    const int k = nearbyVehicles(p, list);
    for (int i = 0; i < k; ++i) {
        if (!exists(list[i]) || !n::IS_ENTITY_A_VEHICLE(list[i])) continue;
        const float d = distTo(list[i], at);
        if (d > reach) continue;
        const Entity e = pn::GET_PED_IN_VEHICLE_SEAT(list[i], -1);
        Entity car;
        if (!e.valid() || stopOf(e) || cantTellOut(e, p, &car)) continue;
        reach = d;
        best = e;
    }
    return best;
}
// The stop a row means: whom you aim at, else the nearest.
Stop* mine(const Vec3& at) {
    if (Stop* s = stopOf(aimedPerson())) return s;
    Stop* best = nullptr;
    float d = 1e9f;
    for (Stop& s : g_stops) {
        if (!s.any() || !there(s)) continue;
        const float x = distTo(s.who, at);
        if (x < d) {
            d = x;
            best = &s;
        }
    }
    return best;
}

// Stops `e` (aimed at, or the nearest): `aimed` says which, for the reach and the words.
void stopPerson(const Entity& e, const Entity& p, const Vec3& at, bool aimed) {
    if (Stop* s = stopOf(e)) {
        if (s->step == Step::Running || s->step == Step::Fighting) return shout(*s, p);
        return notify("you have stopped them already");
    }
    Entity car;
    const char* why = leftAlone(e, p);
    if (!why && pn::IS_PED_IN_ANY_VEHICLE(e)) why = cantTellOut(e, p, &car);
    if (why) return notify("can't stop them: %s", why);
    const float d = distTo(e, at);
    if (aimed && d > kAimReach) return notify("they're too far away (25 m)");
    const bool suspect = g_call.on && e == g_call.suspect;
    if (suspect && d > kSuspectReach) return notify("get closer to the suspect (6 m)");
    startStop(e, p, car, suspect);
    if (suspect && stopOf(e)) {
        g_call.running = false;  // stopped now: Let go lets them go
        endCallout(nullptr);
    }
}
void stopRow(const Entity& p) {
    const Vec3 at = n::GET_ENTITY_COORDS(p);
    const Entity aimed = aimedPerson();
    if (aimed.valid()) return stopPerson(aimed, p, at, true);
    // One who runs or fights within earshot is who you mean, before a passer-by.
    for (Stop& s : g_stops)
        if ((s.step == Step::Running || s.step == Step::Fighting) && there(s) && distTo(s.who, at) <= kAimReach) return shout(s, p);
    Entity e = nearestFree(p, at, kStopReach);
    if (!e.valid()) e = nearestDriver(p, at, kDriverReach);
    if (!e.valid()) return notify("no one to stop within 8 m. Aim at someone");
    stopPerson(e, p, at, false);
}

// ---- what you do with them
// The vehicle people are put in: your patrol vehicle, else the one you last drove.
Entity rideNear(const Vec3& at) {
    Entity v;
    if (!g_can.putIn) return v;
    if (carThere()) v = g_car;
    else if (g_can.lastVehicle) v = n::GET_PLAYERS_LAST_VEHICLE();
    if (!exists(v) || !n::IS_ENTITY_A_VEHICLE(v) || n::IS_ENTITY_DEAD(v) || distTo(v, at) > kVehicleReach) return Entity{};
    return v;
}
// Why `a` can't be done with them now, or nullptr.
const char* cantDo(Act a, const Stop& s) {
    const bool heldFree = s.step == Step::Held, cuffed = s.step == Step::Cuffed || s.step == Step::Led;
    if (s.step == Step::GettingOut) return "they're still getting out";
    if (s.step == Step::Leaving) return "they're being taken away";
    if (a == aLetGo || a == aOrderAway) return nullptr;
    if (s.step == Step::Running) return "they're running: catch up and Stop them again";
    if (s.step == Step::Fighting) return "they have a gun out: Stop them again, or defend yourself";
    if (s.step == Step::InCar) return a == aHandOver || a == aPutIn || a == aGetOut ? nullptr : "they're in the vehicle: get them out first";
    switch (a) {
    case aTakeGun: return !s.searched ? "search them first" : !gunsOn(s) ? "they have no gun" : nullptr;
    case aArrest: return cuffed ? "they're cuffed already" : nullptr;
    case aFine:
    case aWarn: return cuffed ? "they're cuffed: Let go, or Hand over" : nullptr;
    case aLead:
    case aStay:
    case aPutIn:
    case aGetOut:
    case aHandOver: return heldFree ? "cuff them first" : nullptr;
    default: return nullptr;
    }
}
void beginWork(Act a, Stop& s, const Entity& p, const Vec3& at) {
    if (g_work.on()) return notify("finish what you're doing first");
    if (pn::IS_PED_IN_ANY_VEHICLE(p)) return notify("get out of the vehicle first");
    if (g_can.footing && (n::IS_ENTITY_IN_AIR(p) || n::IS_PED_SWIMMING(p))) return notify("not here: stand on solid ground");
    const Vec3 to = n::GET_ENTITY_COORDS(s.who);
    if (dist2d(to, at) > kWorkReach) return notify("get closer to them (3 m)");
    const Task t = taskOf(a);
    if (g_can.heading && dist2d(to, at) > 0.1f) n::SET_ENTITY_HEADING(p, std::atan2(-(to.x - at.x), to.y - at.y));  // radians
    if (g_can.pose) {
        pn::TASK_START_SCENARIO_IN_PLACE_HASH(p, t.scenario);
        g_posing = p;
        g_poseAt = g_clock;
        g_poseSeen = false;
    }
    g_work.act = a;
    g_work.stop = int(&s - g_stops);
    g_work.until = g_clock + t.secs;
    g_work.look = g_clock + kLookEvery;
    stayPut(s, p);
    s.renew = g_clock + kHoldRenew;
    s.until = std::max(s.until, g_clock + kHoldSecs);
    if (a == aSearch) beginScan(s);  // what they carry now, not a minute ago
    sound::play(t.starts);
}
// Asks the game to take the next gun they still have. It takes by carry class (handguns 2, long guns 3, as Kerosene's
// notes have it); a gun that is still there at the next try goes by the other class.
void takeGuns(Stop& s) {
    for (int i = 0; i < s.armCount; ++i) {
        if (!person::isGun(armIs(s, i)) || !has(s, armHash(s, i))) continue;
        const bool handgun = (armIs(s, i) == person::Arm::Handgun) == (g_work.tries++ % 2 == 0);
        g_takeArms.run([&] { pn::REMOVE_PED_WEAPONS_OF_TYPE(s.who, handgun ? 2 : 3); });
        return;
    }
}
int cashOf(const Stop& s) {
    int v = 0;
    g_askMoney.run([&] { v = pn::GET_PED_MONEY(s.who); });
    return v;
}
// The Handcuffs row is on, and neither the native that puts them on nor the one that takes them off is missing or faulted.
bool cuffsWanted() { return g_want[fCuffs].load() && !g_flagWhy[fCuffs] && !g_cuff.off() && !g_uncuff.off(); }
void finishWork(const Entity& p) {
    const Act a = g_work.act;
    Stop& s = g_stops[g_work.stop];
    endWork();
    standUp(p);
    switch (a) {
    case aSearch: {
        while (s.scan >= 0 && armsReady()) scan(s, kMaxArms * 100);  // all but always done frames ago
        s.searched = true;
        s.money = cashOf(s);
        char found[120];
        Line l(found, sizeof found);
        foundLine(s, &l);
        const bool gun = gunsOn(s) > 0;
        if (illegal(s) && !s.found) {
            s.found = true;
            ++g_score.finds;
        }
        sound::play(gun ? sound::kGun : illegal(s) ? sound::kFind : sound::kClean);
        notify("found: %s", found);
        break;
    }
    case aCheckId:
        s.idSeen = true;
        sound::play(s.is.wantedFor ? sound::kWanted : sound::kClean);
        if (s.is.wantedFor) notify("%s %s, %d. WANTED: %s", s.is.first, s.is.last, s.is.age, s.is.wantedFor);
        else notify("%s %s, %d: clean record", s.is.first, s.is.last, s.is.age);
        break;
    case aTakeGun: {
        int kept = 0, gone = 0;
        for (int i = 0; i < s.armCount;) {
            if (!person::isGun(armIs(s, i)) || g_askArms.off() || has(s, armHash(s, i))) {
                kept += person::isGun(armIs(s, i));
                ++i;
                continue;
            }
            ++gone;
            for (int j = i + 1; j < s.armCount; ++j) s.arms[j - 1] = s.arms[j];
            --s.armCount;
        }
        g_score.guns += gone;
        s.disarmed = s.disarmed || gone > 0;
        if (gone) sound::play(sound::kFind);
        if (!gone) notify("the game didn't let go of the gun: they still have it");
        else if (kept) notify("%d gun%s taken, %d still on them: take again", gone, gone == 1 ? "" : "s", kept);
        else notify("%d gun%s taken", gone, gone == 1 ? "" : "s");
        break;
    }
    case aArrest: {
        s.step = Step::Cuffed;
        if (cuffsWanted()) {
            s.cuffed = true;  // written down before it is done: a fresh copy takes them off
            s.cuffAsk = g_clock + 1.5;
            noteLeft();
            if (!g_cuff.run([&] { pn::CUFF_PED(s.who); })) s.cuffed = false;
        }
        s.until = g_clock + kCuffedSecs;
        s.renew = g_clock + kHoldRenew;
        stayPut(s, p);
        ++g_score.arrests;
        sound::play(s.cuffed ? sound::kCuffs : sound::kDone);
        notify(reasonFor(s) ? "under arrest. Lead them to your vehicle, or hand them over"
                            : "under arrest, with nothing against them yet: search them or check their ID");
        break;
    }
    case aFine: {
        const int fine = 80 + 20 * int(person::pick(s.number, 12, 7)) + (illegal(s) && s.searched ? 100 : 0);
        const int cash = g_setMoney.off() ? 0 : cashOf(s);
        const int paid = std::min(fine, cash);
        if (paid > 0) g_setMoney.run([&] { pn::SET_PED_MONEY(s.who, cash - paid); });
        if (paid >= fine) notify("fined $%d, paid", fine);
        else if (paid > 0) notify("fined $%d: $%d paid, a ticket for the rest", fine, paid);
        else notify("fined $%d: they got a ticket", fine);
        sound::play(sound::kDone);
        s.money = cash - paid;
        keepAsLast(s);
        return letGo(s);
    }
    case aWarn:
        notify("warned and let go");
        sound::play(sound::kDone);
        keepAsLast(s);
        return letGo(s);
    default: return;
    }
    keepAsLast(s);
}

void putIn(Stop& s, const Vec3& at) {
    const Entity v = rideNear(at);
    if (!v.valid()) return notify("bring your vehicle within 8 m first");
    if (distTo(s.who, at) > kVehicleReach) return notify("they're too far from you (8 m)");
    for (const int seat : {1, 2, 0}) {  // the back seats, then the one beside the driver
        if (!n::IS_VEHICLE_SEAT_FREE(v, seat)) continue;
        n::SET_PED_INTO_VEHICLE(s.who, v, seat);
        if (pn::GET_PED_IN_VEHICLE_SEAT(v, seat) != s.who) continue;
        s.ride = v;
        s.step = Step::InCar;
        s.until = g_clock + kCuffedSecs;
        sound::play(sound::kDone);
        return notify("in the vehicle. Hand them over when you're ready");
    }
    notify("no seat for them in it");
}
void handOver(Stop& s, const Entity& p, const Vec3& at) {
    if (distTo(s.who, at) > kVehicleReach) return notify("get closer to them (8 m)");
    const bool riding = s.step == Step::InCar;
    keepAsLast(s);
    sound::play(sound::kRadio);
    notify("%s: %s", riding ? "handed over" : "a unit takes them from here", reasonFor(s) ? "a good arrest" : "nothing against them, they'll be out in an hour");
    if (riding) return takeAway(s);
    s.step = Step::Leaving;  // out of the world once you have walked off, not before your eyes
    s.until = g_clock + kLeavingSecs;
    stayPut(s, p);
}
void doAct(Act a, Stop& s, const Entity& p) {
    if (!there(s)) return drop(s), notify("they're gone");
    if (const char* why = cantDo(a, s)) return notify("%s", why);
    if (a == aPutIn && s.step == Step::InCar) a = aGetOut;  // the row again: out
    if (a == aLead && s.step == Step::Led) a = aStay;
    if (workingOn(s) && a != aLetGo && a != aOrderAway) return notify("finish what you're doing first");
    const Vec3 at = n::GET_ENTITY_COORDS(p);
    switch (a) {
    case aLead:
        s.step = Step::Led;
        s.pace = 0;  // the next look gives them the task
        s.until = g_clock + kCuffedSecs;
        return notify("they come with you");
    case aStay:
        s.step = Step::Cuffed;
        s.renew = g_clock + kHoldRenew;
        return stayPut(s, p), notify("they wait here");
    case aPutIn: return putIn(s, at);
    case aGetOut:
        pn::TASK_LEAVE_ANY_VEHICLE(s.who);
        s.step = Step::Cuffed;
        s.ride = Entity{};
        s.renew = g_clock + 3.0;  // stands once they're out
        return notify("out of the vehicle");
    case aHandOver: return handOver(s, p, at);
    case aLetGo:
    case aOrderAway: {
        const bool wanted = s.idSeen && s.is.wantedFor;
        if (s.step == Step::Cuffed || s.step == Step::Led || s.step == Step::InCar) --g_score.arrests;  // no arrest after all
        keepAsLast(s);
        letGo(s, a == aOrderAway ? p : Entity{});
        sound::play(sound::kDone);
        return notify(wanted ? "let go, though they're wanted" : a == aOrderAway ? "sent off" : "let them go");
    }
    default: return beginWork(a, s, p, at);
    }
}

// ---- over time
// Every frame while someone is being made up their mind about, or you are at work.
bool stopsHurry() {
    if (g_work.on() || g_posing.valid() || anyKept()) return true;
    if (g_duty && !armsReady()) return true;
    for (const Stop& s : g_stops)
        if (s.any() && (s.scan >= 0 || s.reactAt > 0.0)) return true;
    return false;
}
void stopsFrame(const Entity& p) {
    if (g_duty && !armsReady()) readArms(16);
    if (g_work.on()) stillPosing(p);  // every frame: you can't leave it for another unseen
    else standUp(p);
    for (Stop& s : g_stops) {
        if (!s.any() || (s.scan < 0 && s.reactAt <= 0.0)) continue;
        const bool decides = s.step == Step::Held && s.reactAt > 0.0 && g_clock >= s.reactAt && armsReady();
        if (s.scan < 0 && !decides) continue;
        if (!there(s)) {
            drop(s);
            notify("they're gone");
            continue;
        }
        scan(s, 12);
        if (decides && s.scan < 0) react(s, p);
    }
    if (!g_work.on()) return;
    Stop& s = g_stops[g_work.stop];
    if (g_clock < g_work.look && g_clock < g_work.until) return;
    g_work.look = g_clock + kLookEvery;
    if (!there(s)) {
        drop(s);
        standUp(p);
        return notify("they're gone");
    }
    if (pn::IS_PED_IN_ANY_VEHICLE(p) || distTo(s.who, n::GET_ENTITY_COORDS(p)) > kWalkedOff) {
        endWork();
        standUp(p);
        return notify("broken off: you walked away");
    }
    if (g_work.act == aTakeGun) takeGuns(s);
    if (g_clock >= g_work.until) finishWork(p);
}

int paceOf(const Entity& p, float behind) {  // as Kerosene's bodyguards keep up
    const float v = n::GET_ENTITY_SPEED(p);
    const int pace = v < 2.2f ? 1 : v < 5.f ? 2 : 3;
    return behind > 7.f ? std::min(3, pace + 1) : pace;
}
// Twice a second.
void stopsLook(const Entity& p, const Vec3& at) {
    for (Stop& s : g_stops) {
        if (!s.any()) continue;
        if (!there(s)) {
            const bool died = exists(s.who) && n::IS_ENTITY_A_PED(s.who) && n::IS_ENTITY_DEAD(s.who);
            drop(s);
            notify(died ? "they're dead: the stop is over" : "they're gone: the stop is over");
            continue;
        }
        const float d = distTo(s.who, at);
        if (s.cuffAsk > 0.0 && g_clock >= s.cuffAsk) {
            s.cuffAsk = 0.0;
            bool on = true;
            const Entity e = s.who;
            g_isCuffed.run([&] { on = pn::IS_PED_CUFFED(e); });
            if (!on) {
                s.loose = true;
                logf("CUFF_PED: the game says they aren't cuffed: hands up instead");
                if (s.step == Step::Cuffed) stayPut(s, p);
            }
        }
        switch (s.step) {
        case Step::GettingOut:
            if (!pn::IS_PED_IN_ANY_VEHICLE(s.who)) {
                s.step = Step::Held;
                s.until = g_clock + kHoldSecs;
                s.renew = g_clock + kHoldRenew;
                s.reactAt = g_clock + kReactSecs;
                pn::TASK_HANDS_UP(s.who, kHandsUpMs, p);
            } else if (g_clock >= s.until) {
                s.car = Entity{};  // they never left it
                letGo(s);
                notify("they won't get out: let go");
            }
            break;
        case Step::Held:
        case Step::Cuffed:
            if (d > (s.step == Step::Held ? kLetGo : kLeftBehind)) {
                letGo(s);
                notify("too far away: let them go");
            } else if (g_clock >= s.until) {
                letGo(s);
                notify("held long enough: let them go");
            } else if (g_clock >= s.renew) {
                if (!pn::IS_PED_IN_ANY_VEHICLE(s.who)) stayPut(s, p);
                s.renew = g_clock + kHoldRenew;
            }
            break;
        case Step::Led: {
            if (d > kLeftBehind || g_clock >= s.until) {
                letGo(s);
                notify("too far away: let them go");
                break;
            }
            if (workingOn(s)) {  // they stand while you are at it, and are told to follow again after it
                s.pace = 0;
                break;
            }
            const int pace = paceOf(p, d);
            if (pace == s.pace && g_clock < s.renew) break;
            pn::TASK_FOLLOW_TO_OFFSET_OF_ENTITY(s.who, p, gg::vec(0.9f, -0.9f, 0.f), float(pace));  // beside you, a step back
            s.pace = pace;
            s.renew = g_clock + kHoldRenew;
            break;
        }
        case Step::Running:
        case Step::Fighting:
            if (d > kGotAway || g_clock >= s.until) {
                const bool ran = s.step == Step::Running;
                letGo(s);
                notify(ran ? "they got away" : "you got away from them");
            } else if (s.step == Step::Running && g_can.blips) {
                follow(&s.blip, n::GET_ENTITY_COORDS(s.who));
            }
            break;
        case Step::InCar:
            if (!exists(s.ride) || !pn::IS_PED_IN_ANY_VEHICLE(s.who)) {
                s.step = Step::Cuffed;
                s.ride = Entity{};
                s.renew = g_clock;
            } else if (d > kGotAway || g_clock >= s.until) {
                letGo(s);
                notify("too far away: let them go");
            }
            break;
        case Step::Leaving:
            if (d > kLeavingFar || g_clock >= s.until) takeAway(s);
            break;
        default: break;
        }
    }
}

// ---- the prompt: what the next press does -------------------------------------------------------------------------
struct Offer {
    Entity who;  // not valid: nothing offered
    int count = 0, at = 0;
    Act acts[kActs] = {};
    void add(Act a) { acts[count++] = a; }
    Act now() const { return acts[at]; }
} g_offer;
double g_nextSearch = 0.0;
bool g_promptShown = false;

void offersFor(const Stop& s, const Vec3& at, Offer* o) {
    const auto add = [&](Act a) {
        const Act row = a == aStay ? aLead : a == aGetOut ? aPutIn : a;
        if ((row >= kRowActs || !g_cmdWhy[row]) && !cantDo(a, s)) o->add(a);
    };
    const bool gun = s.searched && gunsOn(s) > 0;
    switch (s.step) {
    case Step::Running:
    case Step::Fighting: return o->add(aStop);
    case Step::InCar: return add(aHandOver), add(aGetOut), add(aLetGo);
    case Step::Cuffed:
    case Step::Led:
        if (gun) add(aTakeGun);
        if (!s.searched) add(aSearch);
        if (rideNear(at).valid()) add(aPutIn);
        add(s.step == Step::Led ? aStay : aLead);
        add(aHandOver);
        if (!s.idSeen) add(aCheckId);
        if (s.searched) add(aSearch);
        return add(aLetGo);
    case Step::Held:
        if (gun) add(aTakeGun);
        if (reasonFor(s)) add(aArrest);
        if (!s.searched) add(aSearch);
        if (!s.idSeen) add(aCheckId);
        if (!reasonFor(s)) add(aLetGo);
        add(aWarn);
        add(aFine);
        if (reasonFor(s)) add(aLetGo);
        else add(aArrest);
        if (s.searched) add(aSearch);
        return;
    default: return;
    }
}
// Who the next press is about, and the choices: whom you aim at, else a stop close by, else someone free close by.
Offer lookAround(const Entity& p) {
    Offer o;
    const int mode = picked(pPrompt);  // 0 near or aimed at, 1 aimed at, 2 off
    if (mode == 2) return o;
    if (g_work.on()) {
        o.who = g_stops[g_work.stop].who;
        o.add(aBreakOff);
        return o;
    }
    const Vec3 at = n::GET_ENTITY_COORDS(p);
    const bool riding = pn::IS_PED_IN_ANY_VEHICLE(p);
    const Entity aimed = riding ? Entity{} : aimedPerson();
    Stop* s = stopOf(aimed);
    if (aimed.valid() && !s) {
        Entity car;
        if (distTo(aimed, at) <= kAimReach && !leftAlone(aimed, p) && (!pn::IS_PED_IN_ANY_VEHICLE(aimed) || !cantTellOut(aimed, p, &car))) {
            o.who = aimed;
            o.add(aStop);
        }
        return o;
    }
    if (!s) {
        float d = 1e9f;
        for (Stop& x : g_stops) {
            if (!x.any() || (riding && x.step != Step::InCar) || !there(x)) continue;
            const float to = distTo(x.who, at);
            const float reach = x.step == Step::Running || x.step == Step::Fighting ? kAimReach : kVehicleReach;
            if (to > reach || to >= d) continue;
            d = to;
            s = &x;
        }
    }
    if (s) {
        if (!there(*s)) return o;
        offersFor(*s, at, &o);
        if (o.count) o.who = s->who;
        return o;
    }
    if (riding || mode == 1 || stopCount() >= kMaxStops) return o;
    // The one offered stays offered while they are near (no flicker between two, and no search of the street).
    Entity e = g_offer.who, car;
    const bool still = e.valid() && !stopOf(e) && exists(e) && distTo(e, at) <= kPromptReach + 1.f && !leftAlone(e, p) &&
                       (!pn::IS_PED_IN_ANY_VEHICLE(e) || !cantTellOut(e, p, &car));
    if (!still) {
        if (g_clock < g_nextSearch) return o;
        g_nextSearch = g_clock + 0.5;
        e = nearestFree(p, at, kPromptReach);
        if (!e.valid()) e = nearestDriver(p, at, kPromptReach + 1.f);
        if (!e.valid()) return o;
    }
    o.who = e;
    o.add(aStop);
    return o;
}
void sayPrompt() {
    if (!g_canPrompt) return;
    if (!g_offer.who.valid()) {
        if (g_promptShown) g_gg->prompt(nullptr, nullptr, nullptr, 0, 0, nullptr, nullptr);
        g_promptShown = false;
        return;
    }
    char about[170] = "", more[64] = "";
    const Stop* s = stopOf(g_offer.who);
    if (s) describe(*s, about, sizeof about);
    const char* first = kActNames[g_offer.now()];
    if (s && s->step == Step::Running) first = "Shout: stop!";
    if (s && s->step == Step::Fighting) first = "Shout: drop it!";
    if (g_offer.count > 1) snprintf(more, sizeof more, "Other: %s", kActNames[g_offer.acts[(g_offer.at + 1) % g_offer.count]]);
    const PromptKeys& k = kPromptKeys[picked(pKeys)];
    g_promptShown = g_gg->prompt(about, first, more, k.first, k.second, onPrompt, nullptr) != 0;
}
void refreshOffer(const Entity& p) {
    const Offer was = g_offer;
    g_offer = lookAround(p);
    // The choice you stepped to stays while the person and the choices do.
    if (was.who == g_offer.who && was.count == g_offer.count && std::equal(was.acts, was.acts + was.count, g_offer.acts)) g_offer.at = was.at;
    sayPrompt();
}
void clearOffer() {
    g_offer = Offer{};
    sayPrompt();
}
// A press on the prompt: exactly what it said, about whom it was said, asked again.
void pressPrompt(bool second, const Entity& p) {
    if (!g_offer.who.valid()) return;
    if (second) {
        g_offer.at = (g_offer.at + 1) % g_offer.count;
        return sayPrompt();
    }
    const Act a = g_offer.now();
    const Entity who = g_offer.who;
    if (a == aBreakOff) {
        endWork();
        standUp(p);
        notify("broken off");
    } else if (a == aStop) {
        stopPerson(who, p, n::GET_ENTITY_COORDS(p), true);
    } else if (Stop* s = stopOf(who)) {
        doAct(a, *s, p);
    }
    refreshOffer(p);
}
