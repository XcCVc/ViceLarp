// The checks of the stops: every step, every refusal, every way a stop can break off, the prompt, the sounds, what is
// made up about people, a game build that lacks a native (each in turn), a reload in the middle, and 10,000 random
// presses. Part of host.cpp.
#pragma once
#include <mutex>

#include "../police_sound.h"
#include "world.h"

namespace {
// ---- the sounds: what PlaySoundW of Windows' winmm is given, kept instead of played
std::mutex g_soundLock;
std::vector<std::vector<uint8_t>> g_wavs;  // every sound, as a WAV file
BOOL WINAPI fakePlaySound(const wchar_t* sound, HMODULE, DWORD flags) {
    const uint8_t* b = reinterpret_cast<const uint8_t*>(sound);
    if (!b || !(flags & 0x0004) || std::memcmp(b, "RIFF", 4)) return FALSE;  // SND_MEMORY
    uint32_t size;
    std::memcpy(&size, b + 4, 4);
    std::lock_guard<std::mutex> hold(g_soundLock);
    g_wavs.emplace_back(b, b + size + 8);
    return TRUE;
}
int played() {
    std::lock_guard<std::mutex> hold(g_soundLock);
    return int(g_wavs.size());
}
// The real one's first bytes made a jump to ours, in this process only.
bool openFakeSound() {
    const HMODULE m = LoadLibraryW(L"winmm.dll");
    const FARPROC real = m ? GetProcAddress(m, "PlaySoundW") : nullptr;
    void* at = nullptr;
    std::memcpy(&at, &real, sizeof at);
    DWORD was = 0;
    if (!at || !VirtualProtect(at, 12, PAGE_EXECUTE_READWRITE, &was)) return false;
    uint8_t jump[12] = {0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0};  // mov rax, ours; jmp rax
    BOOL(WINAPI* ours)(const wchar_t*, HMODULE, DWORD) = fakePlaySound;
    std::memcpy(jump + 2, &ours, 8);
    std::memcpy(at, jump, sizeof jump);
    FlushInstructionCache(GetCurrentProcess(), at, sizeof jump);
    return true;
}
// Whether sound `k` was played after the first `before` ones, at the row's volume: the same WAV this makes of it. The
// addon plays on a thread of its own, so it may be a moment: two seconds at most.
bool heard(sound::Kind k, int before) {
    static int16_t want[sound::kMaxSamples];
    const size_t bytes = size_t(sound::render(k, 0.6f, want)) * 2;
    for (int wait = 0; wait < 400; ++wait) {
        {
            std::lock_guard<std::mutex> hold(g_soundLock);
            for (size_t i = size_t(before); i < g_wavs.size(); ++i)
                if (g_wavs[i].size() == 44 + bytes && !std::memcmp(g_wavs[i].data() + 44, want, bytes)) return true;
        }
        Sleep(5);
    }
    return false;
}

// ---- the people of a test
uint64_t handle(size_t i) { return kPedBase + i; }
Ped& ped(size_t i) { return W.peds[i]; }
person::Facts factsAt(size_t i) {
    gg::Entity e;
    e.a = handle(i);
    e.b = 1;
    return person::factsOf(person::numberOf(e, ped(i).model), ped(i).male);
}
// A person at (x, y) as person 0 for whom `want` holds, found among the models.
template <typename F>
Ped someone(float x, float y, F&& want) {
    W.peds = {pedAt(x, y)};
    for (int i = 0; i < 20000 && !want(factsAt(0)); ++i) ped(0).model += 0x10001;
    return ped(0);
}
bool cleanPerson(const person::Facts& f) { return !f.wantedFor && !f.things; }
bool wantedPerson(const person::Facts& f) { return f.wantedFor && !f.things; }

void mood(int m) { set("How people react", float(m)); }
void street() {  // calm(), and the addon has seen that nobody is left of the last street
    calm();
    seconds(1);
    g_note.clear();
}
bool allFree() {
    for (const Ped& p : W.peds)
        if (p.exists && p.ped && !p.dead && !p.untouched()) return false;
    return !posing() && W.blips.empty();
}

// Person 0 stopped, then taken to a step of the stop (they carry a pistol and $42, and stand 2 m from you).
enum Stage { sOut, sHeldUp, sSearching, sAsking, sTaking, sCuffing, sFining, sWarning, sCuffedStage, sLedStage, sRiding, sLeavingStage, sRunner, sShooter, kStages };
const char* const kStageNames[kStages] = {"getting out", "hands up", "being searched", "having their ID checked", "having the gun taken", "being cuffed",
                                          "being fined", "being warned", "cuffed", "led", "in the vehicle", "handed over", "running", "with a gun out"};
bool take(Stage to) {
    street();
    mood(0);
    W.pose = 0;
    if (to == sOut) {
        W.vehs.push_back(carWith(3.f, 0.f));
        W.aimed = handle(0);
        tap("Stop");
        return ped(0).doing == Doing::Leave && ped(0).inCar;
    }
    if (to == sRunner || to == sShooter) {
        mood(2);
        for (int i = 0; i < 300; ++i) {
            W.peds = {pedAt(2.f, 0.f)};
            if (to == sShooter) ped(0).weapons = {kServicePistol};
            tap("Stop");
            seconds(1.5);
            if (ped(0).doing == (to == sRunner ? Doing::Flee : Doing::Combat)) return true;
            tap("Let go");
        }
        return false;
    }
    set("Handcuffs", 1.f);
    W.vehs.push_back(Vehicle{});
    W.vehs[0].x = 4.f;
    W.lastVehicle = kVehBase;
    someone(2.f, 0.f, wantedPerson);
    ped(0).weapons = {kServicePistol};
    ped(0).money = 42;
    W.aimed = handle(0);
    tap("Stop");
    seconds(1);
    if (to == sHeldUp) return ped(0).doing == Doing::HandsUp;
    if (to == sSearching) return tap("Search"), W.pose == kInspectAnim;
    if (to == sAsking) return tap("Check ID"), W.pose == kPhoneAnim;
    if (to == sFining) return tap("Fine"), W.pose == kNotebookAnim;
    if (to == sWarning) return tap("Warn"), W.pose == kGuardAnim;
    if (to == sTaking) {
        W.keepsGuns = true;
        tap("Search");
        seconds(5);
        return tap("Take the gun"), W.pose == kInspectAnim;
    }
    tap("Cuff and arrest");
    if (to == sCuffing) return W.pose == kInspectAnim;
    seconds(3);
    if (to == sCuffedStage) return ped(0).cuffed && ped(0).doing == Doing::Stand;
    if (to == sLedStage) return tap("Lead them"), seconds(1), ped(0).doing == Doing::Follow;
    if (to == sRiding) return tap("Put in the vehicle"), ped(0).inCar;
    tap("Hand over");  // sLeavingStage: on foot, they wait for the unit
    return ped(0).exists && said("a unit takes them");
}

// ---- what needs no world: the sounds and the made-up people
void testPure() {
    static int16_t a[sound::kMaxSamples], b[sound::kMaxSamples];
    bool loud = true, soft = true, whole = true;
    for (int k = 0; k < sound::kKinds; ++k) {
        const int n = sound::render(sound::Kind(k), 1.f, a), m = sound::render(sound::Kind(k), .5f, b);
        int peak = 0, half = 0;
        for (int i = 0; i < n; ++i) peak = std::max(peak, std::abs(int(a[i])));
        for (int i = 0; i < m; ++i) half = std::max(half, std::abs(int(b[i])));
        if (n <= 0 || n > sound::kMaxSamples || n != m || std::abs(int(a[0])) > 400 || std::abs(int(a[n - 1])) > 400) whole = false;
        if (peak < 3000 || peak > 24000) loud = false;
        if (std::abs(half * 2 - peak) > 4) soft = false;
        if (sound::render(sound::Kind(k), 0.f, a) != n) whole = false;
        for (int i = 0; i < n; ++i)
            if (a[i]) soft = false;
    }
    ck(whole, "every sound: a second at most, and no click at either end");
    ck(loud && soft, "loud enough and never at full scale; half the volume is half as loud, and none is silence");

    int things = 0, wanted = 0, run = 0, draw = 0, calmRuns = 0, unarmed = 0;
    bool same = true, ages = true;
    constexpr int kMany = 20000;
    for (int i = 0; i < kMany; ++i) {
        gg::Entity e;
        e.a = 0x1000u + uint64_t(i) * 16;
        e.b = 7;
        const uint64_t who = person::numberOf(e, 0xABC);
        const person::Facts f = person::factsOf(who, i % 2), g = person::factsOf(who, i % 2);
        same = same && f.first == g.first && f.last == g.last && f.age == g.age && f.things == g.things && f.wantedFor == g.wantedFor;
        ages = ages && f.age >= 18 && f.age <= 70;
        things += f.things != 0;
        wanted += f.wantedFor != nullptr;
        const uint32_t t = uint32_t(i);
        run += person::reactionOf(who, t, person::kMoods[1], false) == person::Reaction::Run;
        draw += person::reactionOf(who, t, person::kMoods[1], true) == person::Reaction::Draw;
        unarmed += person::reactionOf(who, t, person::kMoods[2], false) == person::Reaction::Draw;
        calmRuns += person::reactionOf(who, t, person::kMoods[0], true) != person::Reaction::Comply;
    }
    ck(same && ages, "a person's name, age, pockets and record are the same every time they are asked; ages 18 to 70");
    ckf(things > kMany / 5 && things < kMany / 2 && wanted > kMany / 10 && wanted < kMany / 5, "of %d people %d carry something and %d are wanted", kMany,
        things, wanted);
    ckf(std::abs(run - kMany * 15 / 100) < kMany / 100 && std::abs(draw - kMany * 20 / 100) < kMany / 100 && !unarmed,
        "Normal: 15%% run (%d of %d) and 20%% of those with a gun draw it (%d); no one without a gun draws", run, kMany, draw);
    ck(calmRuns == 0, "Calm: all comply, armed or not");
}

// ---- who is stopped, and who isn't
void testWho() {
    street();
    mood(0);
    W.peds = {pedAt(3, 0), pedAt(0, 3), pedAt(-3, 0), pedAt(0, -3), pedAt(6, 0), pedAt(2, 2), pedAt(1, 1), pedAt(1, 2)};
    ped(0).player = true;
    ped(1).dead = true;
    ped(2).pop = 7;  // a story mission's cast
    ped(3).inCar = true;
    ped(4).pop = 8;  // a scene the game runs
    ped(5).human = false;
    ped(6).side = pn::kCops;
    ped(7).story = 0x072B3FF4u;  // on the street as anyone (type 4), but one of the story's
    const char* const kWhy[] = {"a player", "dead", "a mission", "in a vehicle", "a mission", "an animal", "a fellow officer", "a story character"};
    bool refused = true;
    for (size_t i = 0; i < W.peds.size(); ++i) {
        W.aimed = handle(i);
        tap("Stop");
        if (ped(i).handsUp || ped(i).blocking || !said(kWhy[i])) {
            std::printf("      aimed at person %d: \"%s\"\n", int(i), g_note.c_str());
            refused = false;
        }
    }
    ck(refused, "Stop leaves players, the dead, mission and scene people, animals, fellow officers and story characters alone, and says why");
    W.aimed = 0;
    tap("Stop");
    seconds(1);
    bool none = true;
    for (const Ped& p : W.peds) none = none && !p.handsUp && !p.blocking;
    ck(none && said("no one") && !prompting(), "nobody near who can be stopped: nothing done, no prompt, \"no one\" said");
    for (int mode = 1; mode <= 3; ++mode) {
        street();
        W.nearbyMode = mode;
        W.peds = {pedAt(2, 2)};
        W.vehs.push_back(carWith(3, 3));
        tap("Stop");
        seconds(1);
        ck(ped(0).handsUp == 0 && said("no one") && !prompting(),
           mode == 1   ? "a null nearby array: no crash, no one"
           : mode == 2 ? "a nearby array that can't be read: no crash, no one"
                       : "a count far too large to be true: not the array, nothing read from it");
    }

    street();
    W.peds = {pedAt(5, 0), pedAt(3, 3)};
    const int mark = played();
    tap("Stop");  // the nearest within 8 m: (3,3), 4.2 m
    ck(ped(1).handsUp == 1 && ped(1).handsMs == 10000 && ped(1).blocking && ped(1).keep && ped(0).handsUp == 0,
       "Stop takes the nearest person within 8 m: hands up for 10 s, ignoring other events");
    ck(heard(sound::kStop, mark), "with a whistle");
    seconds(10);
    ck(ped(1).handsUp == 2, "the hold is renewed before it runs out");
    tap("Stop");
    ck(ped(0).handsUp == 1 && textOf("Duty").find("stopped now") != std::string::npos, "a second person can be stopped beside the first");
    tap("Send off");  // the nearest of the two
    ck(ped(1).flee == 1 && ped(1).untouched() && ped(0).blocking, "Send off: the nearest one runs off and reacts normally again; the other stays");
    tap("Let go");
    ck(ped(0).untouched() && ped(0).cleared >= 1, "Let go lets the other one go");
    tap("Search");
    ck(said("stop someone first"), "a row with nobody stopped says so");
    W.aimed = handle(0);
    tap("Stop");  // the one aimed at, even though another is nearer
    ck(ped(0).handsUp >= 2 && !ped(1).blocking, "Stop takes the person you aim at first");
    tap("Stop");
    ck(said("already"), "and says so when they are stopped already");
    tap("Let go");
    ped(0).x = 30.f;
    tap("Stop");
    ck(said("too far away") && !ped(0).blocking, "aimed at from more than 25 m: too far");

    street();
    W.peds = {pedAt(2, 0)};
    tap("Stop");
    W.x = 40.f;  // walk away
    seconds(1);
    ck(ped(0).untouched() && ped(0).cleared >= 1, "walk more than 30 m away: they are let go");
    W.x = 0.f;
    ped(0).cleared = 0;
    tap("Stop");
    seconds(125);
    ck(ped(0).untouched() && ped(0).cleared == 1, "a stop ends by itself after two minutes of nothing");

    for (int way = 0; way < 2; ++way) {
        street();
        W.peds = {pedAt(3, 0)};
        tap("Stop");
        const bool held = ped(0).handsUp == 1;
        if (way) ped(0).model ^= 0xFFFF;  // the game gave the handle to someone else
        else ped(0).ped = false;          // or to something that isn't a person
        resetCalls();
        seconds(1);
        tap("Let go");
        ck(held && callsOf(CLEAR_PED_TASKS) == 0 && callsOf(SET_BLOCKING_OF_NON_TEMPORARY_EVENTS) == 0 && callsOf(SET_PED_KEEP_TASK) == 0 &&
               callsOf(TASK_HANDS_UP) == 0,
           way ? "a handle that now names someone else is dropped and never touched" : "a handle that no longer names a person is dropped and never touched");
    }

    street();
    W.peds = {pedAt(3, 0)};
    ped(0).record = true;  // a record that is no story character's
    tap("Stop");
    ck(ped(0).handsUp == 1, "someone the game keeps a record of who isn't of the story can be stopped");
    tap("Let go");

    // four at most
    street();
    for (int i = 0; i < 6; ++i) W.peds.push_back(pedAt(1.f + float(i), 0));
    for (int i = 0; i < 6; ++i) tap("Stop");
    int stopped = 0;
    for (const Ped& p : W.peds) stopped += p.blocking;
    ck(stopped == 4 && said("four people"), "four people at once at most: the next is refused, and nothing is done to them");
    W.aimed = handle(1);
    tap("Let go");
    ck(!ped(1).blocking && ped(0).blocking && ped(2).blocking && ped(3).blocking, "aim at one of them and Let go: only that one goes");
}

// ---- the prompt
void testPrompt() {
    street();
    mood(0);
    seconds(2);
    ck(!prompting(), "nobody near: no prompt");
    W.peds = {pedAt(3.f, 0.f)};
    seconds(1);
    ck(prompting() && g_prompt.first == "Stop them" && g_prompt.second.empty() && g_prompt.about.empty() && g_prompt.keys[0] == 'Y' && g_prompt.keys[1] == 'N',
       "someone within 4 m: \"Stop them\", on Y");
    const int before = ped(0).handsUp;
    ck(promptPress(0) && (ticks(1), ped(0).handsUp == before + 1), "one press stops them");
    seconds(0.5);
    ck(prompting() && g_prompt.first == "Search them" && g_prompt.second == "Other: Check their ID" && g_prompt.about == "Not identified",
       "then it offers \"Search them\", and the other press something else");
    std::set<std::string> seen;
    for (int i = 0; i < 12; ++i) {
        seen.insert(g_prompt.first);
        promptPress(1);
        ticks(1);
    }
    ck(seen.count("Check their ID") && seen.count("Let them go") && seen.count("Warn and let go") && seen.count("Write a fine") && seen.count("Cuff and arrest") &&
           !seen.count("Take the gun") && !seen.count("Lead them"),
       "the other press goes round all that can be done now, and nothing that can't");
    while (g_prompt.first != "Check their ID") promptPress(1), ticks(1);
    seconds(2);
    ck(g_prompt.first == "Check their ID", "the choice stays where you left it");
    ck(promptPress(0) && (ticks(1), W.pose == kPhoneAnim), "too far or near, the press does what it said") ;
    seconds(1);
    ck(g_prompt.first == "Break off", "at work it offers to break off");
    promptPress(0);
    ticks(1);
    ck(W.pose == 0 && said("broken off") && ped(0).blocking, "which ends your animation and leaves them stopped");
    set("Prompt keys", 1.f);
    seconds(0.5);
    ck(g_prompt.keys[0] == 'U' && g_prompt.keys[1] == 'O', "Prompt keys: U and O");
    set("Prompt keys", 2.f);
    seconds(0.5);
    ck(prompting() && g_prompt.keys[0] == 0 && g_prompt.keys[1] == 0, "or the controller alone");
    set("Prompt keys", 0.f);
    vanish(0);
    promptPress(0);
    resetCalls();
    ticks(1);
    ck(actions() - callsOf(GET_PED_NEARBY_PEDS) - callsOf(GET_PED_NEARBY_VEHICLES) - callsOf(GET_ENTITY_PLAYER_IS_FREE_AIMING_AT) == 0,
       "a press about someone who went that moment does nothing");
    seconds(2);
    ck(!prompting(), "and the prompt goes");

    street();
    W.peds = {pedAt(20.f, 0.f), pedAt(2.f, 0.f)};
    W.aimed = handle(0);
    seconds(1);
    const bool aimed = prompting() && (promptPress(0), ticks(1), ped(0).handsUp == 1 && ped(1).handsUp == 0);
    ck(aimed, "whom you aim at (25 m) goes before who is near");
    tap("Let go");
    set("Prompt", 1.f);
    W.aimed = 0;
    seconds(2);
    ck(!prompting(), "Prompt: Aimed at only");
    set("Prompt", 2.f);
    W.aimed = handle(1);
    seconds(2);
    ck(!prompting(), "Prompt: Off");
    set("Prompt", 0.f);
    seconds(1);
    const bool back = prompting();
    set("On duty", 0.f);
    ticks(2);
    const bool gone = !prompting();
    resetCalls();
    ticks(120);
    ck(back && gone && totalCalls() == 0, "duty off: the prompt goes at once, and nothing more runs");
    set("On duty", 1.f);
    ticks(2);
    W.aimed = 0;
    {
        street();
        for (int i = 0; i < 60; ++i) W.peds.push_back(pedAt(10.f + float(i), 5.f));
        for (int i = 0; i < 20; ++i) W.vehs.push_back(carWith(12.f + float(i), 9.f, 5.f));
        seconds(1);
        resetCalls();
        seconds(4);
        ckf(totalCalls() < 4 * 700, "a street of 80 people and 20 vehicles: %d natives a second, all told", totalCalls() / 4);
    }
}

// ---- search, ID, the gun
void testSearch() {
    street();
    mood(0);
    someone(2.f, 0.f, cleanPerson);
    ped(0).weapons = {kServicePistol, kKnifeW, kFlashlightW};
    ped(0).money = 42;
    tap("Stop");
    tap("Take the gun");
    ck(said("search them first"), "Take the gun before a search: search them first");
    seconds(1);
    int mark = played();
    tap("Search");
    ck(W.pose == kInspectAnim && ped(0).doing == Doing::HandsUp && ped(0).blocking, "Search: you look them over (Stand Inspect), their hands are up");
    ckf(std::fabs(W.heading - std::atan2(-2.f, 0.f)) < 0.01f, "you face them (%.2f rad)", double(W.heading));
    ck(heard(sound::kStart, mark), "with a sound as it starts");
    tap("Search");
    ck(said("finish what"), "one thing at a time");
    mark = played();
    seconds(4);
    ck(W.pose == 0 && said("found: Service Pistol, Knife, $42"), "after 4 s: the guns and the cash they really carry, as a short list (no tools)");
    ck(heard(sound::kGun, mark), "with a sharp sound for the gun");
    ck(textOf("Last stop") == "Not identified. Found: Service Pistol, Knife, $42" || (ticks(60), textOf("Last stop") == "Not identified. Found: Service Pistol, Knife, $42"),
       "and it stays in the page's Last stop line");
    ck(textOf("Duty").find("1 find,") != std::string::npos, "a find, in the shift's score");
    seconds(0.5);
    ck(g_prompt.first == "Take the gun" && g_prompt.second == "Other: Cuff and arrest" && g_prompt.about.find("Service Pistol") != std::string::npos,
       "the prompt has it too, and offers the gun next, then the arrest");
    g_note.clear();
    tap("Search");
    seconds(5);
    ck(said("found: Service Pistol, Knife, $42") && textOf("Duty").find("1 find,") != std::string::npos, "searched again: the same, and no second find");
    mark = played();
    tap("Take the gun");
    seconds(3);
    ck(!ped(0).weapons.count(kServicePistol) && ped(0).weapons.count(kKnifeW) && said("1 gun taken"), "Take the gun: it is really off them, the rest stays");
    ck(textOf("Duty").find("1 gun taken") != std::string::npos, "and counted");
    tap("Take the gun");
    ck(said("no gun"), "no second time");
    tap("Search");
    seconds(5);
    ck(said("found: Knife, $42"), "a new search asks the game again: no gun now");
    tap("Let go");

    street();
    someone(2.f, 0.f, cleanPerson);
    tap("Stop");
    seconds(1);
    mark = played();
    tap("Search");
    mark = played();
    seconds(5);
    ck(said("found: nothing") && heard(sound::kClean, mark), "nothing on them: says so, with a soft note");
    seconds(0.5);
    ck(g_prompt.first == "Check their ID", "and the ID is next");
    {
        street();
        someone(2.f, 0.f, [](const person::Facts& f) { return f.things == (person::kDrugs | person::kKnife | person::kStolen); });
        const person::Facts f = factsAt(0);
        tap("Stop");
        tap("Search");
        seconds(5);
        const std::string first = g_note;
        ck(said(f.drugs) && said("a knife") && said(f.stolen), "drugs, a knife and stolen goods: the mod's own, all named");
        tap("Let go");
        seconds(2);
        tap("Stop");
        tap("Search");
        seconds(5);
        ck(g_note == first, "the same person, stopped again: the same things");
    }

    street();
    someone(2.f, 0.f, wantedPerson);
    person::Facts f = factsAt(0);
    tap("Stop");
    mark = played();
    tap("Check ID");
    ck(W.pose == kPhoneAnim && heard(sound::kRadio, mark), "Check ID: you call it in (Stand Cellphone), the radio clicks");
    mark = played();
    seconds(4);
    ck(said(f.first) && said(f.last) && said("WANTED") && said(f.wantedFor) && heard(sound::kWanted, mark), "wanted: the name, the age, what for, and a sound");
    seconds(0.5);
    ck(g_prompt.first == "Cuff and arrest", "an arrest is offered next");
    tap("Let go");
    ck(said("though they're wanted"), "letting them go says so");
    street();
    someone(2.f, 0.f, cleanPerson);
    f = factsAt(0);
    tap("Stop");
    tap("Check ID");
    seconds(4);
    ck(said(f.first) && said("clean record"), "clean: says so");
    tap("Search");
    seconds(5);
    ck(g_prompt.first == "Let them go", "clean and nothing on them: letting them go is offered next");

    // refusals of the hands
    ped(0).x = 4.5f;
    tap("Search");
    ck(said("get closer") && W.pose == 0, "farther than 3 m: get closer");
    ped(0).x = 2.f;
    W.air = true;
    tap("Search");
    const bool noAir = said("solid ground");
    W.air = false;
    W.swims = true;
    tap("Search");
    ck(noAir && said("solid ground"), "not in the air, not while swimming");
    W.swims = false;
    W.inCar = true;
    W.in = kVehBase;
    W.vehs.push_back(Vehicle{});
    tap("Search");
    ck(said("get out of the vehicle"), "not from a vehicle");
    W.inCar = false;
    tap("Search");
    W.x = -4.f;
    seconds(0.5);
    ck(W.pose == 0 && said("walked away") && ped(0).blocking, "walk away in the middle: broken off, they are still stopped");
    W.x = 0.f;

    // guns that give trouble
    street();
    W.peds = {pedAt(2, 0)};
    ped(0).weapons = {kServicePistol, kOddPistol, kCarbine};
    tap("Stop");
    tap("Search");
    seconds(5);
    tap("Take the gun");
    seconds(3);
    ck(ped(0).weapons.empty() && said("3 guns taken"), "three guns, one the game carries as another kind: all taken in one go");
    ped(0).weapons = {kServicePistol};
    W.keepsGuns = true;
    tap("Search");
    seconds(5);
    tap("Take the gun");
    seconds(3);
    ck(said("didn't let go of the gun") && textOf("Duty").find("4 guns taken") != std::string::npos, "a gun the game keeps on them: says so, and it isn't counted");
}

// ---- cuffs, leading, the vehicle, handing over, fine and warning
void testArrest(bool bridge) {
    // as it comes: the handcuffs are off, and none of their natives is called
    ck(valueOf("Handcuffs") == 0.f && callsOf(CUFF_PED) + callsOf(UNCUFF_PED) + callsOf(IS_PED_CUFFED) == 0, "Handcuffs starts off");
    street();
    W.vehs.push_back(Vehicle{});
    W.vehs[0].x = 4.f;
    W.lastVehicle = kVehBase;
    someone(2.f, 0.f, wantedPerson);
    tap("Stop");
    seconds(1);
    resetCalls();
    tap("Cuff and arrest");
    seconds(15);
    const bool up = ped(0).doing == Doing::HandsUp && ped(0).blocking && said("arrest");
    tap("Lead them");
    seconds(1);
    const bool led = ped(0).doing == Doing::Follow;
    tap("Lead them");
    const bool stays = ped(0).doing == Doing::HandsUp;
    tap("Put in the vehicle");
    const bool in = ped(0).inCar;
    tap("Let go");
    seconds(2);
    ck(up && led && stays && in && ped(0).untouched() && callsOf(CUFF_PED) + callsOf(UNCUFF_PED) + callsOf(IS_PED_CUFFED) == 0,
       "with Handcuffs off an arrest holds them with their hands up, and none of the three natives is called at any step");
    take(sCuffedStage);
    set("Handcuffs", 0.f);
    tap("Let go");
    ck(ped(0).untouched(), "switched off with someone in them: they still come off");
    take(sHeldUp);
    int mark = played();
    tap("Lead them");
    ck(said("cuff them first"), "Lead, Put in and Hand over ask for the cuffs first");
    tap("Cuff and arrest");
    ck(W.pose == kInspectAnim, "Cuff and arrest: an animation of 2 s");
    mark = played();
    seconds(2.5);
    ck(ped(0).cuffed && ped(0).doing == Doing::Stand && ped(0).blocking && W.pose == 0 && heard(sound::kCuffs, mark),
       "cuffed: they stand where they are, with the ratchets' clicks");
    ck(said("nothing against them yet"), "with nothing known against them it says so");
    seconds(20);
    ck(ped(0).cuffed && ped(0).doing == Doing::Stand, "and they stay");
    tap("Fine");
    const bool noFine = said("cuffed");
    tap("Cuff and arrest");
    ck(noFine && said("already"), "no fine and no second cuffs on one who is cuffed");
    tap("Check ID");
    seconds(4);
    tap("Lead them");
    seconds(1);
    ck(ped(0).doing == Doing::Follow && ped(0).pace == 1.f, "Lead them: they walk beside you");
    tap("Search");
    seconds(2);
    const bool stood = ped(0).doing == Doing::Stand;
    seconds(3.5);
    ck(stood && said("found") && ped(0).doing == Doing::Follow, "search them on the way: they stand for it, and walk on with you after it");
    W.speed = 4.f;
    seconds(1);
    ck(ped(0).pace == 2.f, "run, and they run");
    W.speed = 0.f;
    seconds(1);
    tap("Lead them");
    ck(ped(0).doing == Doing::Stand && ped(0).cuffed, "Lead them again: they wait");
    seconds(0.5);
    std::set<std::string> offered;
    for (int i = 0; i < 12; ++i) offered.insert(g_prompt.first), promptPress(1), ticks(1);
    ck(offered.count("Put them in the vehicle") && offered.count("Hand them over") && offered.count("Lead them") && !offered.count("Write a fine"),
       "with your vehicle near the prompt offers it");
    if (bridge) {
        W.carExists = true;
        W.carModel = kStanier;
        W.cx = 3.f;
        W.cy = 3.f;
        tap("Spawn patrol vehicle");
        spawned(kStanier, kCar);
        tap("Put in the vehicle");
        ck(ped(0).inCar && ped(0).in == kCar && W.carSeats.count(1), "Put in the vehicle: the back seat of your patrol vehicle, before the one you last drove");
    } else {
        W.vehs[0].x = 30.f;
        tap("Put in the vehicle");
        const bool tooFar = said("within 8 m");
        W.vehs[0].x = 4.f;
        W.vehs[0].seats[1] = handle(99);
        tap("Put in the vehicle");
        ck(tooFar && ped(0).inCar && ped(0).in == kVehBase && W.vehs[0].seats[2] == handle(0),
           "Put in the vehicle: the one you last drove, within 8 m, the next back seat when one is taken");
    }
    tap("Search");
    ck(said("get them out first"), "no search in there");
    tap("Put in the vehicle");
    seconds(2);
    ck(!ped(0).inCar && ped(0).cuffed && ped(0).blocking, "Put in the vehicle again: out they come, still cuffed");
    seconds(3);
    ck(ped(0).doing == Doing::Stand, "and stand");
    tap("Put in the vehicle");
    mark = played();
    const int arrests = textOf("Duty").find("0 arrests") == std::string::npos;
    tap("Hand over");
    ck(!ped(0).exists && said("a good arrest") && arrests && heard(sound::kRadio, mark), "Hand over from the vehicle: they are gone, a good arrest, counted");
    if (bridge) W.carExists = false;

    take(sLeavingStage);
    seconds(5);
    const bool waits = ped(0).exists && ped(0).cuffed;
    W.x = -30.f;
    seconds(1);
    ck(waits && !ped(0).exists, "handed over on foot: they stand until you have walked off, then they are gone");
    take(sLeavingStage);
    seconds(31);
    ck(!ped(0).exists, "or after half a minute");
    take(sLeavingStage);
    W.keepsPeople = true;
    seconds(31);
    ck(ped(0).exists && ped(0).untouched(), "one the game keeps is let go instead, uncuffed, and given back to it so they can stream out");

    take(sCuffedStage);
    tap("Let go");
    ck(ped(0).untouched() && textOf("Duty").find("stopped now") != std::string::npos ? true : ped(0).untouched(), "Let go takes the cuffs off");
    take(sRiding);
    tap("Let go");
    const bool stillIn = ped(0).inCar && !ped(0).cuffed && !ped(0).blocking;
    seconds(2);
    ck(stillIn && !ped(0).inCar && ped(0).untouched(), "Let go in the vehicle: uncuffed, and they get out");

    // cuffs that don't hold
    take(sHeldUp);
    W.cuffsHold = false;
    tap("Cuff and arrest");
    seconds(5);
    ck(ped(0).doing == Doing::HandsUp && ped(0).blocking, "the game says the cuffs didn't take: hands up instead, and they stay all the same");
    tap("Let go");
    ck(ped(0).untouched(), "and the cuffs are taken off all the same");

    // money
    take(sHeldUp);
    ped(0).money = 2000;
    tap("Fine");
    ck(W.pose == kNotebookAnim, "Fine: you write it down (Write Notebook)");
    seconds(4);
    const int paid = 2000 - ped(0).money;
    ckf(paid >= 80 && paid <= 300 && paid % 20 == 0 && said("paid") && ped(0).untouched(), "$%d from the cash they carry, and they go", paid);
    take(sHeldUp);
    ped(0).money = 30;
    tap("Fine");
    seconds(4);
    ck(ped(0).money == 0 && said("$30 paid, a ticket for the rest"), "less on them than the fine: what they have, and a ticket");
    take(sHeldUp);
    ped(0).money = 0;
    tap("Fine");
    seconds(4);
    ck(ped(0).money == 0 && said("got a ticket"), "nothing on them: a ticket");
    take(sHeldUp);
    tap("Warn");
    ck(W.pose == kGuardAnim, "Warn: a word (Police Guard)");
    seconds(3);
    ck(ped(0).untouched() && W.pose == 0 && said("warned and let go"), "then they go");
}

// ---- those who run, and those who draw
void testReactions() {
    street();
    mood(0);
    bool comply = true;
    for (int i = 0; i < 100; ++i) {
        W.peds = {pedAt(2, 0)};
        ped(0).weapons = {kServicePistol};
        tap("Stop");
        seconds(1.5);
        comply = comply && ped(0).doing == Doing::HandsUp && !ped(0).flee && !ped(0).combat;
        tap("Let go");
    }
    ck(comply, "Calm: 100 stops of people with guns, and all keep their hands up");
    int runs = 0, draws = 0, armed = 0;
    mood(2);
    for (int i = 0; i < 300; ++i) {
        W.peds = {pedAt(2, 0)};
        if (i % 2) ped(0).weapons = {kServicePistol}, ++armed;
        tap("Stop");
        seconds(1.5);
        runs += ped(0).doing == Doing::Flee;
        draws += ped(0).doing == Doing::Combat;
        if (ped(0).combat && !(i % 2)) draws = 100000;
        tap("Let go");
    }
    // The shares are of a made-up crowd, but the same one every time: a wide margin is only for a change of the crowd.
    ckf(runs > 45 && runs < 135 && draws > 45 && draws < 105, "Rough: of 300 stops %d ran, and %d of the %d with a gun drew it; no one else did", runs, draws, armed);

    ck(take(sRunner), "one who runs");
    int blip = W.blips.empty() ? 0 : W.blips.begin()->first;
    ck(blip && said("running"), "is marked on the map, and you are told");
    ped(0).x = 60.f;
    seconds(1);
    ck(W.blips.count(blip) && W.blips[blip].x == 60.f, "the marker follows them");
    W.blips.clear();  // the game dropped it
    seconds(1);
    ck(W.blips.size() == 1 && !W.blips.count(blip), "one the game dropped is made again");
    tap("Stop");
    const bool deaf = ped(0).doing == Doing::Flee;
    W.x = 52.f;
    W.aimed = handle(0);
    seconds(0.5);
    ck(deaf && prompting() && g_prompt.first == "Shout: stop!", "catch up: the prompt says to shout");
    tap("Stop");
    ck(ped(0).doing == Doing::HandsUp && W.blips.empty() && said("give up"), "a shout within 10 m stops them, the marker goes");
    seconds(5);
    ck(ped(0).doing == Doing::HandsUp, "and they don't run again");
    W.x = 0.f;
    seconds(1);
    ck(take(sRunner), "another");
    ped(0).x = 200.f;
    seconds(1);
    ck(ped(0).untouched() && W.blips.empty() && said("got away"), "more than 150 m away: they got away, everything undone");
    ck(take(sRunner), "another");
    ped(0).x = 100.f;
    seconds(91);
    ck(ped(0).untouched() && W.blips.empty() && said("got away"), "after a minute and a half too");

    ck(take(sShooter) && said("gun out"), "one who draws: you are told");
    seconds(0.5);
    ck(prompting() && g_prompt.first == "Shout: drop it!", "the prompt says to shout");
    int shouts = 0;
    while (ped(0).doing == Doing::Combat && ++shouts < 40) tap("Stop");
    ckf(ped(0).doing == Doing::HandsUp && shouts < 40, "a shout may end it (here after %d)", shouts);
    tap("Search");
    seconds(5);
    ck(said("Service Pistol"), "and they can be searched");
    ck(take(sShooter), "another");
    ped(0).dead = true;
    seconds(1);
    ck(said("dead") && W.pose == 0, "one who is shot: the stop is over, and nothing is done to the body");
}

// ---- drivers
void testDrivers() {
    ck(take(sOut), "the driver of a vehicle that stands still is told to get out");
    seconds(2);
    ck(!ped(0).inCar && ped(0).doing == Doing::HandsUp, "out they come, and put their hands up");
    tap("Let go");
    ck(ped(0).inCar && ped(0).in == kVehBase && W.vehs[0].seats[-1] == handle(0) && !ped(0).blocking, "Let go: back behind the wheel, free to drive on");
    tap("Stop");
    seconds(2);
    W.vehs[0].seats[-1] = handle(77);
    tap("Let go");
    ck(!ped(0).inCar && ped(0).untouched(), "someone else in their seat meanwhile: they go on foot");
    take(sOut);
    seconds(2);
    W.vehs[0].exists = false;
    tap("Let go");
    ck(!ped(0).inCar && ped(0).untouched(), "their vehicle gone meanwhile: the same");
    take(sOut);
    seconds(2);
    W.vehs[0].model ^= 0x77;  // the game gave the handle to another vehicle
    W.vehs[0].seats.clear();
    tap("Let go");
    ck(!ped(0).inCar && ped(0).untouched(), "their vehicle's handle given to another vehicle meanwhile: they are not seated in that");

    street();
    W.vehs.push_back(carWith(3.f, 0.f, 9.f));
    W.aimed = handle(0);
    tap("Stop");
    seconds(1);
    ck(ped(0).inCar && !ped(0).blocking && said("moving") && !prompting(), "a vehicle on the move: refused, and never offered");
    W.vehs[0].speed = 0.f;
    W.vehs[0].air = true;
    tap("Stop");
    ck(!ped(0).blocking && said("in the air"), "nor one in the air");
    W.vehs[0].air = false;
    W.aimed = kVehBase;  // the vehicle itself
    seconds(1);
    ck(prompting() && g_prompt.first == "Stop them", "aim at a vehicle that stands: its driver is offered");
    W.aimed = 0;
    seconds(1);
    ck(prompting() && promptPress(0) && (ticks(1), ped(0).doing == Doing::Leave), "and stand beside it: the same");
    tap("Let go");
    ck(said("still getting out"), "while they get out, nothing else");
    ped(0).left = 100000;
    seconds(9);
    ck(ped(0).inCar && ped(0).untouched() && said("won't get out"), "one who doesn't get out in 8 s is let be");
}

// ---- every step broken off in every way
void testBreaks() {
    struct Way {
        const char* what;
        void (*make)();
        bool left;  // person 0 is there after it, and must have been let go
    };
    const Way kWays[] = {
        {"they vanish", [] { vanish(0); }, false},
        {"they die", [] { ped(0).dead = true; }, false},
        {"the handle is given to a thing", [] { ped(0).ped = false; }, false},
        {"the handle is given to someone else", [] { ped(0).model ^= 0x55; }, false},
        {"a mission takes them over", [] { ped(0).pop = 7; }, false},
        {"you die", [] { W.dead = true; }, true},
        {"a loading screen, and the street is another", [] { W.loading = true; seconds(1); vanish(0); W.loading = false; }, false},
        {"you are far away", [] { W.x = -400.f; }, true},
        {"you play someone else", [] { W.switching = true; seconds(1); W.who = kLucia; W.x = -400.f; W.switching = false; }, true},
        {"duty ends", [] { set("On duty", 0.f); }, true},
        {"Turn Everything Off", [] { effectsOff(); }, true},
        {"F3's End Duty", [] { g_f3Actions["End Duty"].first(g_f3Actions["End Duty"].second); }, true},
    };
    for (const Way& w : kWays) {
        std::string bad;
        const int asks = W.badAsks, touches = W.badTouches;
        for (int st = 0; st < kStages; ++st) {
            if (!take(Stage(st))) {
                bad += std::string(" (not reached: ") + kStageNames[st] + ")";
                continue;
            }
            Ped was = ped(0);
            w.make();
            // Handed over and far away or left alone long enough: they are taken, not let go.
            const bool taken = st == sLeavingStage && W.x < -30.f;
            seconds(3);
            const bool dead = W.dead;
            W.dead = false;
            W.player = true;
            W.who = kJason;
            seconds(2);
            const Ped& p = ped(0);
            bool ok = !posing() && W.blips.empty();
            if (w.left && !taken) ok = ok && p.exists && p.untouched();
            if (taken) ok = ok && !p.exists;
            if (!w.left && p.exists && !dead) ok = ok && p.cleared == was.cleared;  // dropped, never touched
            if (valueOf("On duty") == 0.f) set("On duty", 1.f), ticks(2);
            // Nothing of it is left: the next stop is a new one.
            street();
            W.peds = {pedAt(2, 0)};
            tap("Stop");
            ok = ok && ped(0).doing == Doing::HandsUp;
            tap("Let go");
            ok = ok && allFree();
            if (!ok) bad += std::string(" (") + kStageNames[st] + ")";
        }
        if (W.badAsks != asks || W.badTouches != touches) bad += " (natives on the wrong people)";
        ckf(bad.empty(), "%s, at each of %d steps: the stop ends cleanly%s", w.what, int(kStages), bad.c_str());
    }
    // no player for a while (a scene): nothing is done meanwhile, and the stop goes on after it
    {
        std::string bad;
        for (int st = 0; st < kStages; ++st) {
            if (!take(Stage(st))) bad += " (not reached)";
            W.player = false;
            seconds(1);
            resetCalls();
            seconds(2);
            const bool still = actions() == 0;
            W.player = true;
            seconds(1);
            const bool on = st == sLeavingStage || ped(0).blocking;
            tap("Let go");
            tap("Let go");
            if (st == sLeavingStage) seconds(31);
            seconds(9);  // getting out takes its time
            tap("Let go");
            if (!still || !on || posing() || !W.blips.empty() || (ped(0).exists && !ped(0).untouched())) bad += std::string(" (") + kStageNames[st] + ")";
        }
        ckf(bad.empty(), "no player for 3 s, at each step: nothing is done meanwhile, your animation ends, the stop goes on%s", bad.c_str());
    }
    // your own animation is only ended while it is still the one that was started
    {
        const auto ends = [] { return callsOf(CLEAR_PED_TASKS); };
        take(sSearching);
        resetCalls();
        W.faded = false;  // a scene fades in, and has you do something else
        seconds(1);
        W.faded = true;
        seconds(6);
        const bool scene = W.pose == kSceneAnim && ends() == 0 && ped(0).blocking;
        take(sSearching);
        resetCalls();
        seconds(1);
        W.pose = 0;  // you moved: the game ended it
        ticks(1);
        W.pose = kSceneAnim;  // and the next moment you sat down
        seconds(5);
        const bool moved = W.pose == kSceneAnim && ends() == 0 && said("found");
        take(sSearching);
        W.pose = kSceneAnim;
        W.loading = true;
        ticks(1);
        resetCalls();
        set("On duty", 0.f);
        g_f3Actions["End Duty"].first(g_f3Actions["End Duty"].second);
        W.loading = false;
        seconds(1);
        const bool duty = W.pose == kSceneAnim && ped(0).untouched();
        set("On duty", 1.f);
        ticks(2);
        ckf(scene && moved && duty, "a scene, or you, end your animation: what you do since is left alone (a fade %d, you moved %d, duty ended in it %d)", scene, moved, duty);
        W.pose = 0;
    }
    take(sRiding);
    ped(0).pop = 7;
    tap("Hand over");
    ck(ped(0).exists && said("gone"), "Hand over about someone a mission took over that moment: they stay in the world");
    // two at once, one goes in the middle of the other's search
    take(sHeldUp);
    W.peds.push_back(pedAt(0, 2));
    ped(1).weapons = {kCarbine};
    W.aimed = handle(1);
    tap("Stop");
    seconds(1);
    tap("Search");
    vanish(0);
    seconds(5);
    ck(said("found: Carbine Rifle") && ped(1).blocking, "two at once, one vanishes while you search the other: the search goes on");
    tap("Let go");
    // both of them, duty ending in the middle
    take(sSearching);
    W.peds.push_back(pedAt(0, 2));
    W.aimed = handle(1);
    tap("Stop");
    set("On duty", 0.f);
    ticks(2);
    ck(allFree() && said("The shift:"), "duty ending with one searched and one just stopped: both free, your animation over, the shift's score said");
    set("On duty", 1.f);
    ticks(2);
}

// A native that faults: Kerosene catches it, and it is never called again. (Run last: it stays so while the game runs.)
void testFaults(bool bridge, KeroseneAddonInitFn init, KeroseneApiV1* api) {
    const auto risk = [](uint64_t native, int frames) {
        const int before = W.faults;
        W.faultIn = native;
        for (int i = 0; i < frames && W.faults == before; ++i) riskyTick();
        return W.faults == before + 1;
    };
    // one in the middle of a tick that isn't among those: whoever is stopped is forgotten, so it can't come every frame
    take(sHeldUp);
    press("Search");
    bool once = risk(SET_ENTITY_HEADING, 5);
    seconds(3);
    ck(once && W.faults == 1 && W.pose == 0 && !said("found"), "a fault in an ordinary native: the stop is forgotten, and it doesn't come back by itself");
    W.faultIn = 0;
    street();
    W.peds = {pedAt(2, 0)};
    tap("Stop");
    ck(ped(0).doing == Doing::HandsUp, "and GG Police goes on");
    tap("Let go");

    // ... but not left as they were: three people and two markers' worth of a stop, and a fault in the middle
    const auto crowd = [] {
        const bool cuffed = take(sCuffedStage);
        W.peds.push_back(pedAt(0, 2));
        W.peds.push_back(pedAt(30, 0));
        W.aimed = handle(1);
        tap("Stop");
        W.aimed = 0;
        tap("Request a callout");
        ped(2).x = 14.f;  // close enough: they run
        seconds(1);
        W.aimed = handle(0);
        press("Search");
        return cuffed && ped(0).cuffed && ped(1).blocking && ped(2).blocking && ped(2).flee == 1 && W.blips.size() == 1;
    };
    bool set3 = crowd();
    once = risk(SET_ENTITY_HEADING, 5);
    W.faultIn = 0;
    seconds(2);
    ck(set3 && once && allFree(), "a fault with one cuffed, one with their hands up and a suspect running: all are let go after it, cuffs and markers off");
    set3 = crowd();
    once = risk(SET_ENTITY_HEADING, 5);
    W.faultIn = CLEAR_PED_TASKS;  // and undoing it faults as well, every time
    int before = W.faults;
    for (int i = 0; i < 200; ++i) riskyTick();
    const int again = W.faults - before;
    W.faultIn = 0;
    seconds(2);
    bool off = W.blips.empty();
    for (const Ped& p : W.peds) off = off && !p.blocking && !p.keep && !p.cuffed;
    ckf(set3 && once && again == 3 && off, "undoing it faults too: once for each of the three (%d), never in a loop, and the rest of it is undone", again);
    street();

    // Three faults in half a minute, and Kerosene switches the addon off: no tick any more, and no goodbye either.
    const auto greyed = [] {
        bool all = true;
        for (const Control& c : g_controls) all = all && (c.kind == 3 || c.why.find("Not running") != std::string::npos);
        return all;
    };
    const auto usable = [] { return whyOf("Stop").empty() && whyOf("On duty").empty() && whyOf("Prompt").empty() && whyOf("Sound volume").empty(); };
    W.maxWanted = 4;
    set("No wanted level on duty", 1.f);
    set("Police ignore you on duty", 1.f);
    ticks(2);
    set3 = crowd() && W.maxWanted == 0 && W.ignored;
    once = risk(SET_ENTITY_HEADING, 5);  // the third, say
    W.faultIn = 0;
    Sleep(3300);
    g_note.clear();
    press("Let go");
    const bool told = said("switched off") && greyed();
    ck(set3 && once && told && ped(0).cuffed && W.maxWanted == 0, "switched off by Kerosene after faults: a press says so, and so does every row");
    ck(init(api) == 0 && valueOf("On duty") == 0.f && usable(), "switched on again: off duty, the rows usable");
    seconds(2);
    ck(allFree() && W.maxWanted == 4 && !W.wantedOff && !W.ignored, "and all it left is undone: the wanted limit, the police, the people, the markers");
    set("On duty", 1.f);
    street();
    W.peds = {pedAt(2, 0)};
    press("Stop");
    once = risk(TASK_HANDS_UP, 5);  // the fault in the very tick that began the stop
    W.faultIn = 0;
    const bool begun = ped(0).blocking;
    ck(init(api) == 0 && (seconds(2), once && begun && ped(0).untouched()), "one whose stop only just began is let go as well");
    // No tick for a while (a long load, a pause) is no more than that.
    set("On duty", 1.f);
    ticks(2);
    Sleep(3300);
    g_note.clear();
    press("Stop");
    const bool said1 = said("isn't running") && greyed();
    ticks(2);
    ck(said1 && usable() && textOf("Duty").rfind("On duty", 0) == 0, "no tick for a while: said too, and the rows are back with the next one, duty still on");
    set("No wanted level on duty", 0.f);
    set("Police ignore you on duty", 0.f);
    street();

    // those no one has seen work on a street's person
    struct Case {
        uint64_t native;
        const char* what;
        Stage from;
        const char* row;
        const char* greyed;  // the row that is greyed out then
    };
    const Case kCases[] = {
        {GET_PED_MONEY, "GET_PED_MONEY", sHeldUp, "Search", nullptr},
        {IS_PED_CUFFED, "IS_PED_CUFFED", sHeldUp, "Cuff and arrest", nullptr},
        {REMOVE_PED_WEAPONS_OF_TYPE, "_REMOVE_PED_WEAPONS_OF_TYPE", sHeldUp, "Take the gun", "Take the gun"},
        bridge ? Case{UNCUFF_PED, "UNCUFF_PED", sCuffedStage, "Let go", "Handcuffs"}  // either ends the use of both
               : Case{CUFF_PED, "CUFF_PED", sHeldUp, "Cuff and arrest", "Handcuffs"},
        {DELETE_PED, "DELETE_PED", sRiding, "Hand over", "Hand over"},
        {HAS_PED_GOT_WEAPON, "HAS_PED_GOT_WEAPON", sHeldUp, "Search", "Take the gun"},
    };
    for (const Case& c : kCases) {
        bool ok = take(c.from) || c.native == HAS_PED_GOT_WEAPON;
        if (c.native == REMOVE_PED_WEAPONS_OF_TYPE) tap("Search"), seconds(5);
        press(c.row);
        ok = risk(c.native, 400) && ok;
        const int faults = W.faults;
        // The stop goes on; one who couldn't be taken away is let go and given back.
        seconds(1);
        const bool held = c.native == DELETE_PED ? ped(0).untouched() && ped(0).owned == Ped::Owned::GivenBack : ped(0).blocking;
        resetCalls();
        seconds(5);
        for (const char* row : {"Search", "Take the gun", "Cuff and arrest", "Let go"}) tap(row), seconds(5);
        ok = ok && held && W.faults == faults && callsOf(c.native) == 0 && (!c.greyed || whyOf(c.greyed).find("faulted") != std::string::npos);
        W.peds[0].cuffed = false;  // (UNCUFF_PED faulted: nothing can take them off)
        ok = ok && allFree();
        ckf(ok, "%s faults once: never called again, the stop goes on without it%s", c.what, c.greyed ? ", the row that needs it says why" : "");
        W.faultIn = 0;
    }
    street();
    W.peds = {pedAt(2, 0)};
    ped(0).weapons = {kServicePistol};
    tap("Stop");
    tap("Search");
    seconds(5);
    const bool searched = said("found: ");
    tap("Cuff and arrest");
    seconds(5);
    ck(searched && ped(0).doing == Doing::HandsUp && ped(0).blocking, "with all of them gone: a search still tells the rest, an arrest holds them with their hands up");
    tap("Let go");
    ck(allFree(), "and let go");
}

void testStops(bool bridge) {
    testPure();
    const float volume = valueOf("Sound volume");
    ck(volume == 60.f && valueOf("How people react") == 1.f, "Sound volume starts at 60, How people react at Normal");
    testWho();
    testPrompt();
    set("On duty", 0.f);
    ticks(2);
    set("On duty", 1.f);  // a new shift: the score starts again
    ticks(2);
    testSearch();
    testArrest(bridge);
    testReactions();
    testDrivers();
    testBreaks();
    {
        set("Sound volume", 0.f);
        street();
        W.peds = {pedAt(2, 0)};
        Sleep(100);  // the last one asked before is over
        const int before = played();
        tap("Stop");
        tap("Search");
        seconds(5);
        Sleep(100);
        ck(played() == before, "Sound volume 0: none at all");
        set("Sound volume", 60.f);
    }
    street();
}

// ---- the addon taken away and started afresh, in the middle of each step (ViceHook's reload: no goodbye)
void testReloadAt(Stage st, KeroseneAddonInitFn fresh, KeroseneApiV1* api, std::string* bad) {
    if (!take(st)) {
        *bad += std::string(" (not reached: ") + kStageNames[st] + ")";
        return;
    }
    g_controls.clear();
    if (fresh(api) != 0) *bad += " (no start)";
    W.faded = false;
    seconds(1);
    const bool waits = !ped(0).untouched() || posing();
    W.faded = true;
    seconds(3);
    if (!waits || !allFree()) *bad += std::string(" (") + kStageNames[st] + ")";
}

// ---- a game build without this native or that, each in turn
void testMissingNatives(KeroseneAddonInitFn init, KeroseneAddonShutdownFn shutdown, KeroseneApiV1* api) {
    const uint64_t kAll[] = {PLAYER_PED_ID, DOES_ENTITY_EXIST, IS_ENTITY_DEAD, IS_ENTITY_A_PED, GET_ENTITY_COORDS, GET_ENTITY_MODEL, SET_ENTITY_HEADING,
                             SET_MAX_WANTED_LEVEL, GET_MAX_WANTED_LEVEL, CLEAR_PLAYER_WANTED_LEVEL, SET_DISABLE_PLAYER_WANTED_LEVEL, SET_POLICE_IGNORE_PLAYER,
                             BLIP_ADD_FOR_COORDS, DOES_BLIP_EXIST, SET_BLIP_COORDS, REMOVE_BLIP, GET_VEHICLE_PED_IS_USING, SET_VEHICLE_FIXED,
                             GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, GET_ENTITY_POPULATION_TYPE, IS_PED_IN_ANY_VEHICLE, IS_PED_HUMAN, IS_PED_MALE,
                             GET_PED_RELATIONSHIP_GROUP_HASH, SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, SET_PED_KEEP_TASK, TASK_HANDS_UP, TASK_FLEE_PED,
                             TASK_COMBAT_PED, TASK_STAND_STILL, TASK_FOLLOW_TO_OFFSET_OF_ENTITY, TASK_LEAVE_ANY_VEHICLE, TASK_START_SCENARIO_IN_PLACE_HASH,
                             GET_PED_IN_VEHICLE_SEAT, HAS_PED_GOT_WEAPON, IS_WEAPON_VALID, REMOVE_PED_WEAPONS_OF_TYPE, GET_PED_MONEY, SET_PED_MONEY,
                             SET_ENTITY_AS_MISSION_ENTITY, DELETE_PED, CUFF_PED, UNCUFF_PED, IS_PED_CUFFED, GET_WEAPONTYPE_GROUP, GET_PLAYER_INDEX,
                             IS_PED_A_PLAYER, GET_PED_NEARBY_PEDS, GET_PED_NEARBY_VEHICLES, CLEAR_PED_TASKS, SET_PED_INTO_VEHICLE, IS_VEHICLE_SEAT_FREE,
                             GET_PLAYERS_LAST_VEHICLE, GET_ENTITY_SPEED, IS_ENTITY_IN_AIR, IS_PED_SWIMMING, IS_ENTITY_A_VEHICLE, IS_SCREEN_FADED_IN,
                             GET_IS_LOADING_SCREEN_ACTIVE, IS_PLAYER_SWITCH_IN_PROGRESS, GET_PERSCHAR_INDEX_FROM_PED_INDEX,
                             GET_PERSCHAR_CHARACTER_HASH, SET_ENTITY_AS_NO_LONGER_NEEDED, IS_PED_USING_ANY_SCENARIO,
                             PED_HAS_USE_SCENARIO_TASK};
    std::string bad;
    int greyed = 0;
    for (const uint64_t id : kAll) {
        g_missing = {id};
        g_controls.clear();
        calm();
        resetCalls();
        if (init(api) != 0) bad += " (no start)";
        for (const Control& c : g_controls) greyed += !c.why.empty();
        setAnyway("On duty", 1.f);
        setAnyway("No wanted level on duty", 1.f);
        setAnyway("Police ignore you on duty", 1.f);
        setAnyway("Patrol vehicle on map", 1.f);
        setAnyway("Handcuffs", 1.f);
        ticks(30);
        for (int m = 0; m < 3; ++m) {
            setAnyway("How people react", float(m));
            W.vehs.clear();
            W.vehs.push_back(Vehicle{});
            W.vehs[0].x = 3.f;
            W.lastVehicle = kVehBase;
            W.peds = {pedAt(2, 0), pedAt(40, 0)};
            ped(0).weapons = {kServicePistol, kCarbine};
            ped(0).money = 50;
            for (const char* row : {"Request a callout", "Stop", "Search", "Take the gun", "Check ID", "Cuff and arrest", "Lead them", "Put in the vehicle",
                                    "Put in the vehicle", "Hand over", "Stop", "Fine", "Stop", "Warn", "Stop", "Send off", "Stop", "Let go", "Let go"}) {
                pressAnyway(row);
                ticks(1);
                promptPress(row[0] & 1);
                seconds(4.5);
            }
            for (int i = 0; i < 6; ++i) {
                promptPress(0);
                seconds(3);
            }
            W.vehs.push_back(carWith(-2.f, 0.f));
            pressAnyway("Stop");
            seconds(2);
            pressAll();
            seconds(1);
        }
        shutdown();
        const bool called = callsOf(id) != 0;
        if (called || !allFree() || W.maxWanted == 0 || W.ignored || W.wantedOff) {
            char what[64];
            std::snprintf(what, sizeof what, " (%016llX%s)", (unsigned long long)id, called ? " called" : "");
            bad += what;
            W.pose = 0;
            W.blips.clear();
            W.maxWanted = 5;
            W.ignored = W.wantedOff = false;
        }
    }
    g_missing.clear();
    ckf(bad.empty() && greyed > 0, "each of %d natives missing in turn, every row pressed: it is never called, and all is undone%s", int(sizeof kAll / sizeof kAll[0]),
        bad.c_str());
    g_controls.clear();
}

// ---- 10,000 random presses while the street does as it likes
void testRandom(KeroseneAddonInitFn init, KeroseneAddonShutdownFn shutdown, KeroseneApiV1* api) {
    uint32_t seed = 20261222u;
    const auto roll = [&](uint32_t n) {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        return seed % n;
    };
    g_controls.clear();
    calm();
    W.maxWanted = 4;
    if (init(api) != 0) return ck(false, "starts for the random run");
    for (int i = 0; i < 14; ++i) W.peds.push_back(pedAt(float(roll(20)) - 10.f, float(roll(20)) - 10.f));
    for (int i = 0; i < 4; ++i) W.vehs.push_back(carWith(float(roll(16)) - 8.f, float(roll(16)) - 8.f));
    set("On duty", 1.f);
    set("Handcuffs", 1.f);
    int presses = 0, stops = 0, cuffed = 0, handed = 0;
    const char* const kPolice[] = {"Stop", "Search", "Cuff and arrest", "Lead them"};
    const char* const kFlags[] = {"Handcuffs", "No wanted level on duty", "Police ignore you on duty", "Patrol vehicle on map"};
    while (presses < 10000) {
        const uint32_t r = roll(100);
        if (r < 45) presses += (g_prompt.first != "Break off" || roll(8) == 0) && promptPress(roll(4) == 0);
        else if (r < 60) press(kPolice[roll(4)]), ++presses;
        else if (r < 88) press(kButtons[roll(sizeof kButtons / sizeof kButtons[0])]), ++presses;
        else if (r < 90) set(kFlags[roll(4)], float(roll(2))), ++presses;
        else if (r < 92) set("How people react", float(roll(3))), ++presses;
        else if (r == 92) set("Prompt", float(roll(3))), ++presses;
        else if (r == 93 && roll(6) == 0) set("On duty", float(roll(2))), ++presses;
        else if (r == 94 && roll(20) == 0) shutdown(), ticks(2), init(api), set("On duty", 1.f), ++presses;
        // the street
        for (int k = 0; k < 2; ++k) {
            const size_t i = roll(uint32_t(W.peds.size()));
            Ped& p = ped(i);
            switch (roll(60)) {
            case 0: vanish(i); break;
            case 1: p.dead = true; break;
            case 2: p.ped = roll(3) != 0; break;
            case 3:
            case 4:
            case 5: {  // someone new behind the same handle
                leaveSeats(handle(i));
                p = pedAt(W.x + float(roll(12)) - 6.f, W.y + float(roll(12)) - 6.f);
                p.pop = roll(8) ? 4 : roll(10);
                p.human = roll(12) != 0;
                p.player = roll(20) == 0;
                p.side = roll(12) ? 0x1111u : pn::kCops;
                p.story = roll(15) ? 0 : 0x072B3FF4u;
                if (roll(3) == 0) p.weapons = {roll(2) ? kServicePistol : kCarbine};
                p.money = int(roll(300));
                break;
            }
            case 6: p.x = W.x + float(roll(300)) - 150.f; break;
            case 7: p.x = W.x + 1.5f, p.y = W.y; break;
            case 8: W.aimed = roll(3) ? handle(i) : 0; break;
            case 9: W.aimed = kVehBase + roll(4); break;
            case 10: W.vehs[roll(4)].speed = float(roll(3)); break;
            case 11: W.lastVehicle = roll(4) ? kVehBase + roll(4) : 0; break;
            case 12: W.vehs[roll(4)].exists = roll(5) != 0; break;
            case 13: W.x += float(roll(9)) - 4.f; break;
            case 14: W.blips.clear(); break;
            case 15: W.dead = roll(6) == 0; break;
            case 16: W.loading = roll(6) == 0; break;
            case 17: W.player = roll(8) != 0; break;
            case 18: W.inCar = roll(4) == 0, W.in = kVehBase + roll(4); break;
            case 19: W.faded = roll(5) != 0; break;
            case 20: W.cuffsHold = roll(4) != 0; break;
            case 21: W.keepsPeople = roll(4) == 0; break;
            case 22: W.keepsGuns = roll(4) == 0; break;
            case 23: W.who = roll(2) ? kJason : kLucia; break;
            case 24:
                if (roll(4) == 0) W.pose = posing() ? 0 : kSceneAnim;  // one is left before another begins
                break;
            default: break;
            }
        }
        for (const Ped& p : W.peds) cuffed += p.cuffed, stops += p.blocking, handed += !p.exists;
        ticks(1 + int(roll(60)), roll(50) ? 1.0 / 60.0 : 0.1);
    }
    calm();
    ckf(stops > 1000 && cuffed > 200, "10,000 random presses while people come, go, die and change: no crash (%d looks at someone stopped, %d at someone cuffed)", stops, cuffed);
    // A last street that nothing happens to, and the end of duty: all as it was.
    W.dead = W.loading = false;
    for (int i = 0; i < 6; ++i) W.peds.push_back(pedAt(float(i) - 3.f, 1.5f));
    set("Prompt", 0.f);
    set("On duty", 1.f);
    for (int i = 0; i < 400; ++i) {
        promptPress(int(roll(3) == 0));
        press(kStopRows[roll(12)]);
        ticks(30);
    }
    set("On duty", 0.f);
    ticks(2);
    ck(allFree() && W.maxWanted == 4 && !W.ignored && !W.wantedOff && !prompting() && textOf("Duty") == "Off duty", "and after duty nothing is left changed");
    resetCalls();
    ticks(600);
    ck(totalCalls() == 0, "and nothing runs");
    shutdown();
    g_controls.clear();
}
}  // namespace
