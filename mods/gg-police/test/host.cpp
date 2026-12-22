// Loads GG-Police.asi with a fake Kerosene, a fake ViceHook (../gg-extras/test/fakehook.cpp) and a fake
// GG Engine table, and plays the Police rows through a small made-up world (world.h): `test/run.sh` and
// `build.bat test` run it. The stops' own checks are in stops_test.h.
//   host.exe <work folder> <GG-Police.asi> [bridge]
//     bridge: a Kerosene with the LarpCity bridge (../gg-extras/test/fakekerosene.cpp, loaded as Kerosene.asi);
//     without it, stock Kerosene: the rows that need the bridge must be greyed out and never call it.
#include "world.h"

#include "stops_test.h"

extern "C" __declspec(dllexport) const GgApi* gg_get_api(void) { return &g_table; }

int main(int argc, char** argv) {
    if (argc < 3) return 2;
    const bool bridge = argc > 3 && !std::strcmp(argv[3], "bridge");
    const std::string dir = std::string(argv[1]) + "\\";
    makeTable();
    const HMODULE hook = LoadLibraryA((dir + "ViceHook.dll").c_str());
    if (!openFakeSound()) {
        std::printf("FAIL  no winmm to keep the sounds of\n");
        return 2;
    }
    if (bridge) {
        const HMODULE kero = LoadLibraryA((dir + "Kerosene.asi").c_str());
        if (!kero) {
            std::printf("FAIL  no fake Kerosene.asi in %s\n", argv[1]);
            return 2;
        }
        KeroLarpBridgeV1 b{};
        b.spawn_vehicle = bSpawn;
        b.apply_loadout = bLoadout;
        b.carried_weapons = bCarried;
        reinterpret_cast<void (*)(const KeroLarpBridgeV1*)>(reinterpret_cast<void*>(GetProcAddress(kero, "fakeSetBridge")))(&b);
    }
    const HMODULE addon = hook ? LoadLibraryA(argv[2]) : nullptr;
    if (!hook || !addon) {
        std::printf("load failed %lu\n", GetLastError());
        return 2;
    }
    typedef void (*Handler)(uint64_t, const uint64_t*, int, uint64_t*);
    reinterpret_cast<void (*)(Handler, int (*)(uint64_t))>(reinterpret_cast<void*>(GetProcAddress(hook, "setHandler")))(native, nativeThere);
    std::printf("-- %s\n", bridge ? "Kerosene with the LarpCity bridge" : "stock Kerosene (no bridge)");

    static KeroseneApiV1 a{};
    a.size = sizeof a;
    a.abi_major = 1;
    a.abi_minor = 1;
    a.kerosene_version = "test";
    a.register_tick = [](void*, KeroTickFn f, void*) -> int32_t {
        g_tick = f;
        return 0;
    };
    a.unregister_addon = [](void*) -> int32_t { return 0; };
    a.post_job = [](void*, const char*, KeroJobFn, void*) -> int32_t { return 0; };
    a.menu_create = [](void*, const char*) -> KeroMenu { return 1; };
    a.menu_set_visible = [](void*, KeroMenu, int32_t) -> int32_t { return 0; };
    a.add_action = [](void*, KeroMenu, const char* l, const char*, KeroActionFn f, void* u) -> KeroItem {
        g_f3Actions[l] = {f, u};
        return 1;
    };
    a.add_toggle = [](void*, KeroMenu, const char*, const char*, int32_t, KeroToggleFn, void*) -> KeroItem { return 1; };
    a.add_int = [](void*, KeroMenu, const char*, const char*, int32_t, int32_t, int32_t, int32_t, const char*, KeroIntFn, void*) -> KeroItem { return 1; };
    a.add_float = [](void*, KeroMenu, const char*, const char*, float, float, float, float, const char*, KeroFloatFn, void*) -> KeroItem { return 1; };
    a.add_list = [](void*, KeroMenu, const char*, const char*, const char* const*, uint32_t, int32_t, KeroIntFn, void*) -> KeroItem { return 1; };
    a.add_link = [](void*, KeroMenu, const char*, const char*, KeroMenu) -> KeroItem { return 1; };
    a.add_info = [](void*, KeroMenu, const char* l, const char*, KeroTextFn f, void* u) -> KeroItem {
        g_f3Infos[l] = {f, u};
        return 1;
    };
    a.item_set_label = [](void*, KeroItem, const char*) -> int32_t { return 0; };
    a.item_set_badge = [](void*, KeroItem, int32_t) -> int32_t { return 0; };
    a.item_set_toggle = [](void*, KeroItem, int32_t) -> int32_t { return 0; };
    a.item_set_int = [](void*, KeroItem, int32_t) -> int32_t { return 0; };
    a.item_set_float = [](void*, KeroItem, float) -> int32_t { return 0; };
    a.item_set_list = [](void*, KeroItem, int32_t) -> int32_t { return 0; };
    a.item_remove = [](void*, KeroItem) -> int32_t { return 0; };
    a.notify = [](void*, const char* text) { g_note = text ? text : ""; };
    a.log = [](void*, int32_t, const char*) {};
    a.subscribe = [](void*, uint32_t type, KeroEventFn f, void*) -> int32_t {
        if (type == KEROSENE_EVENT_EFFECTS_OFF) g_effectsOff = f;
        if (type == KEROSENE_EVENT_ENTITY_SPAWNED) g_spawned = f;
        return 1;
    };
    a.unsubscribe = [](void*, int32_t) -> int32_t { return 0; };
    a.menu_clear = [](void*, KeroMenu) -> int32_t { return 0; };
    a.item_set_visible = [](void*, KeroItem, int32_t) -> int32_t { return 0; };
    a.item_set_description = [](void*, KeroItem, const char*) -> int32_t { return 0; };
    a.get_data_dir = [](void*, char* out, uint32_t cap) -> int32_t {
        std::snprintf(out, cap, "%s", "");
        return 0;
    };
    a.get_state = [](void*) -> uint32_t { return 0; };
    a.add_data = [](void*, int32_t, const char*, const char*, uint64_t) -> int32_t { return 0; };
    a.add_location = [](void*, const char*, float, float, float, const char*, const char*, const char*) -> int32_t { return 0; };
    a.add_header = [](void*, KeroMenu, const char*) -> KeroItem { return 1; };
    a.add_text_input = [](void*, KeroMenu, const char*, const char*, const char*, const char*, KeroStringFn, void*) -> KeroItem { return 1; };
    a.item_set_text = [](void*, KeroItem, const char*) -> int32_t { return 0; };
    a.item_set_saved = [](void*, KeroItem, int32_t) -> int32_t { return 0; };

    const auto init = reinterpret_cast<KeroseneAddonInitFn>(reinterpret_cast<void*>(GetProcAddress(addon, "kerosene_addon_init")));
    const auto shutdown = reinterpret_cast<KeroseneAddonShutdownFn>(reinterpret_cast<void*>(GetProcAddress(addon, "kerosene_addon_shutdown")));
    const uint32_t copStyle = joaat("blip_style_cop_persistent"), heatStyle = joaat("blip_style_heat_vehicle");

    // ---- the last run left "On duty" kept as 1 (and two preferences): it must start as 0 all the same
    g_kept["On duty"] = 1.f;
    g_kept["Police ignore you on duty"] = 1.f;
    g_kept["Patrol vehicle on map"] = 1.f;
    ck(init && shutdown && init(&a) == 0 && g_tick, "GG Police loads");
    ck(control("On duty") && valueOf("On duty") == 0.f && g_saved["On duty"] == 0.f,
       "\"On duty\" kept as 1 shows 0 at once, and 0 is kept for the next run");
    deliverLater();  // larp hands the kept 1 back a moment later, menu closed
    ticks(30);
    ck(valueOf("On duty") == 0.f && g_saved["On duty"] == 0.f && totalCalls() == 0,
       "the kept 1 handed back later is not taken as a press: still off duty, no native called");
    // larp hands the kept 1 back after GG Police put the row to 0, and you happen to have F9 open right then
    g_later.emplace_back(int(control("On duty") - &g_controls[0]), 1.f);
    g_menuOpen = true;
    deliverLater();
    g_menuOpen = false;
    ticks(30);
    ck(valueOf("On duty") == 0.f && totalCalls() == 0 && !W.ignored,
       "a kept 1 handed back while F9 is open is not a press either (the row says 0): still off duty");
    ck(textOf("Duty") == "Off duty" && f3Info("Duty") == "Off duty", "the status says Off duty (F9 and F3)");
    ck(valueOf("Police ignore you on duty") == 1.f, "the preferences are kept as they were");

    // ---- the rows
    bool onPage = true, shortAbout = true, shortWhy = true;
    for (const Control& c : g_controls) {
        if (c.page != "Police") onPage = false;
        if (c.about.size() > 60) shortAbout = false;
        if (c.why.size() > 60) shortWhy = false;
    }
    ck(onPage && g_controls.size() == 32, "32 rows, all on the Police page (F9 > Addons > Police)");
    ck(shortAbout && shortWhy, "helper texts and reasons are 60 characters or fewer");
    bool allOff = true;
    for (const char* t : {"On duty", "No wanted level on duty", "Police ignore you on duty", "Patrol vehicle on map", "Handcuffs"})
        if (!control(t) || control(t)->initial != 0.f) allOff = false;
    ck(allOff, "every switch starts off");
    const char* const kBridgeRows[] = {"Spawn patrol vehicle", "Police loadout", "Put back my weapons"};
    bool greyed = true, open = true;
    for (const char* r : kBridgeRows) {
        const Control* c = control(r);
        if (!c || c->why != "Needs the Kerosene that comes with ViceLarp") greyed = false;
        if (!c || !c->why.empty()) open = false;
    }
    if (bridge) ck(open, "with the bridge, Spawn patrol vehicle, Police loadout and Put back my weapons can be used");
    else ck(greyed, "without the bridge, those three rows are greyed: \"Needs the Kerosene that comes with ViceLarp\"");

    // ---- off duty: nothing runs at all
    calm();
    resetCalls();
    ticks(600);
    ck(totalCalls() == 0, "off duty, 10 s of frames call no native at all");
    for (const char* b : {"Spawn patrol vehicle", "Police loadout", "Stop", "Search", "Cuff and arrest", "Send off", "Request a callout"}) {
        g_note.clear();
        pressAnyway(b);
        ticks(2);
        const bool needsBridge = !bridge && (!std::strcmp(b, "Spawn patrol vehicle") || !std::strcmp(b, "Police loadout"));
        if (!said(needsBridge ? "Needs the Kerosene that comes with ViceLarp" : "go on duty first")) {
            std::printf("FAIL  %s off duty: \"%s\"\n", b, g_note.c_str());
            ++g_fails;
        }
    }
    ck(actions() == 0, "off duty, Spawn, Police loadout, the stops' rows and callout only say \"go on duty first\" (or need the bridge)");

    // ---- on duty
    calm();
    W.maxWanted = 4;  // what the game had: put back when duty ends
    resetCalls();
    set("On duty", 1.f);
    ticks(2);
    ck(textOf("Duty").rfind("On duty", 0) == 0 && f3Info("Duty").rfind("On duty", 0) == 0, "On duty, and the status says so");
    ck(W.ignored, "Police ignore you on duty (kept on) is applied with duty");
    {
        seconds(1);  // the weapons this game has are asked once, as duty starts
        resetCalls();
        ticks(60);
        char what[160];
        std::snprintf(what, sizeof what, "on duty with no one near: %d natives in 1 s (the checks run twice a second, the prompt's look four times)",
                      totalCalls());
        ck(totalCalls() < 90, what);
    }
    set("No wanted level on duty", 1.f);
    W.wanted = 3;
    ticks(40);
    ck(W.wanted == 0 && W.wantedOff && W.maxWanted == 0, "No wanted level on duty: stars cleared, held at 0");
    {
        resetCalls();
        W.wanted = 3;
        ticks(1);
        const bool sameFrame = W.wanted == 0;
        ticks(59);
        char what[160];
        std::snprintf(what, sizeof what, "No wanted level on duty: stars cleared the same frame; %d natives in 1 s (a few a frame)",
                      totalCalls());
        ck(sameFrame && totalCalls() <= 6 * 60, what);
    }
    {
        W.loading = true;
        seconds(1);  // the half-second check finds the loading screen
        resetCalls();
        seconds(2);
        const int during = callsOf(CLEAR_PLAYER_WANTED_LEVEL) + callsOf(SET_DISABLE_PLAYER_WANTED_LEVEL);
        W.loading = false;
        W.wanted = 3;
        seconds(1);
        ck(during == 0 && W.wanted == 0, "No wanted level on duty: nothing held during a loading screen, back after it");
    }
    set("No wanted level on duty", 0.f);
    ticks(2);
    ck(!W.wantedOff && W.maxWanted == 4, "No wanted level off: the game's limit (4) is back");
    W.wanted = 2;
    press("Clear wanted level");
    ticks(1);
    ck(W.wanted == 0, "Clear wanted level clears the stars");

    testStops(bridge);

    // ---- a callout
    calm();
    W.peds = {pedAt(40, 0)};
    resetCalls();
    press("Request a callout");
    ticks(1);
    int heat = 0;
    for (const auto& b : W.blips)
        if (b.second.style == heatStyle) heat = b.first;
    ck(heat != 0 && W.blips.size() == 1, "Request a callout: a suspect 25-60 m away, marked on the map");
    ck(said("dispatch reports a suspect on foot, 40 m east"), "dispatch says how far and which way");
    W.peds[0].x = 50.f;
    seconds(1);
    ck(W.blips.count(heat) && W.blips[heat].x == 50.f, "the marker follows the suspect");
    {
        W.blips.erase(heat);  // the game dropped the marker
        resetCalls();
        W.peds[0].x = 52.f;
        seconds(1);
        int again = 0;
        for (const auto& b : W.blips)
            if (b.second.style == heatStyle) again = b.first;
        ck(again != 0 && again != heat && W.blips[again].x == 52.f && W.badRemoves == 0 && W.badMoves == 0,
           "a callout marker the game dropped is never moved again: a new one follows the suspect");
        heat = again;
        W.peds[0].x = 50.f;
    }
    W.x = 37.f;  // within 15 m
    seconds(1);
    ck(W.peds[0].flee == 1 && W.peds[0].blocking, "come within 15 m: the suspect runs");
    W.x = 45.f;  // 5 m from the suspect
    W.aimed = kPedBase + 0;
    g_note.clear();
    press("Stop");
    ticks(1);
    ck(said("the suspect is stopped") && !W.blips.count(heat) && W.peds[0].handsUp == 1, "stopped within 6 m: said so, marker gone");
    press("Let go");
    ticks(1);
    W.aimed = 0;
    calm();
    W.peds = {pedAt(30, 0)};
    press("Request a callout");
    ticks(1);
    W.x = -300.f;
    seconds(1);
    ck(W.blips.empty() && said("got away"), "the suspect more than 250 m away: the callout ends, marker gone");
    calm();
    W.peds = {pedAt(30, 0)};
    press("Request a callout");
    ticks(1);
    seconds(181);
    ck(W.blips.empty() && said("out of time"), "after 3 minutes the callout ends");
    calm();
    W.peds = {pedAt(30, 0)};
    press("Request a callout");
    ticks(1);
    W.peds[0].dead = true;
    seconds(1);
    ck(W.blips.empty() && said("gone"), "the suspect dead: the callout ends");
    calm();
    W.peds = {pedAt(30, 0)};
    press("Request a callout");
    ticks(1);
    W.x = 20.f;
    seconds(1);
    const bool ran = ped(0).flee == 1 && ped(0).blocking;
    ped(0) = pedAt(30, 0);  // the game gave the handle to someone else, who walks there
    resetCalls();
    seconds(1);
    ck(ran && W.blips.empty() && said("gone") && callsOf(SET_BLOCKING_OF_NON_TEMPORARY_EVENTS) == 0 && !ped(0).flee,
       "the running suspect's handle now names someone else: the callout ends, and nothing is done to them");
    calm();
    W.peds = {pedAt(30, 0)};
    press("Request a callout");
    ticks(1);
    ped(0).pop = 7;  // a mission took them over
    W.x = 20.f;
    seconds(1);
    ck(W.blips.empty() && said("gone") && !ped(0).flee && !ped(0).blocking, "a mission takes the suspect over: the callout ends, and nothing is done to them");
    calm();
    W.peds = {pedAt(30, 0)};
    press("Request a callout");
    ticks(1);
    press("Let go");
    ticks(1);
    ck(W.blips.empty() && said("ended"), "Let go ends a callout");
    calm();
    g_note.clear();
    press("Request a callout");
    ticks(1);
    ck(W.blips.empty() && said("no one around"), "nobody around for a callout: says so");

    // ---- the patrol vehicle and the loadout
    calm();
    resetCalls();
    if (!bridge) {
        pressAnyway("Spawn patrol vehicle");
        pressAnyway("Police loadout");
        pressAnyway("Put back my weapons");
        ticks(2);
        ck(bridgeCalls() == 0 && said("Needs the Kerosene that comes with ViceLarp"),
           "without the bridge, the greyed rows never call it, even when their callback is reached");
        g_note.clear();
        press("Get in patrol vehicle");
        ticks(1);
        ck(said("spawn one first") && callsOf(SET_PED_INTO_VEHICLE) == 0, "no patrol vehicle yet: Get in says so");
    } else {
        set("Patrol vehicle", 0.f);
        press("Spawn patrol vehicle");
        ticks(1);
        ck(B.spawns == 1 && B.key == kStanier && B.label == "Police Stanier" &&
               B.setup == "name=Police Stanier;presets=0x8BDE041C,0x2CA274DE,0x7F8AE636,0xD75192A7",
           "Spawn patrol vehicle goes through Kerosene's spawner with its Police Stanier row");
        g_note.clear();
        press("Spawn patrol vehicle");
        ticks(1);
        ck(B.spawns == 1 && said("still"), "a second press while it comes says so and asks nothing");
        W.carExists = W.inCar = true;
        W.cx = 10.f;
        spawned(kStanier, kCar);  // Kerosene made it and seated you (Spawn Inside)
        seconds(1);
        int cop = 0;
        for (const auto& b : W.blips)
            if (b.second.style == copStyle) cop = b.first;
        ck(cop != 0, "the patrol vehicle is learned from Kerosene's spawn event; Patrol vehicle on map (kept on) marks it");
        W.inCar = false;
        W.x = 5.f;
        press("Get in patrol vehicle");
        ticks(1);
        ck(W.inCar && W.seat == -1, "Get in patrol vehicle: the driver's seat");
        press("Repair patrol vehicle");
        ticks(1);
        ck(W.fixed == 1, "Repair patrol vehicle");
        set("Patrol vehicle on map", 0.f);
        seconds(1);
        ck(!W.blips.count(cop), "Patrol vehicle on map off: the marker goes");
        set("Patrol vehicle on map", 1.f);
        seconds(1);
        const bool markedAgain = W.blips.size() == 1;
        W.carModel = 0xDEADBEEFull;  // the game reused the handle for another vehicle
        seconds(1);
        g_note.clear();
        press("Repair patrol vehicle");
        press("Get in patrol vehicle");
        ticks(1);
        ck(markedAgain && W.blips.empty() && W.fixed == 1 && said("spawn one first"),
           "a handle that now names another vehicle is forgotten: its marker goes, Repair and Get in touch nothing");
        W.carModel = kStanier;
        set("Patrol vehicle", 4.f);
        B.spawnR = KEROSENE_QUEUE_FULL;
        g_note.clear();
        press("Spawn patrol vehicle");
        ticks(1);
        ck(B.spawns == 2 && B.key == kBuzzard && said("busy"), "Kerosene busy: says so (Police Buzzard asked)");
        B.spawnR = KEROSENE_OK;
        W.inCar = false;
        W.carExists = false;  // Despawn Previous took it away
        seconds(1);
        ck(W.blips.empty(), "the patrol vehicle gone: its marker goes");
        g_note.clear();
        press("Repair patrol vehicle");
        ticks(1);
        ck(said("spawn one first") && W.fixed == 1, "and Repair asks for a new one");

        // the loadout, and your weapons back
        B.carrying = {0x1B06D571u, 0x99AEEB3Bu};
        set("Melee weapon", 0.f);
        press("Police loadout");
        ticks(1);
        const std::vector<uint32_t> police = {0xB4CEB6BDu, 0x2E40179Cu, 0xC79AFBE5u, 0x5BCC9B46u, 0x304358EDu};
        ck(B.carried == 1 && B.loadouts == 1 && B.weapons == police && B.name == "Police",
           "Police loadout: what you carry is noted, then Kerosene's Loadouts path gives the police set");
        set("Melee weapon", 1.f);
        press("Police loadout");
        ticks(1);
        ck(B.carried == 1 && B.loadouts == 2 && B.weapons.back() == 0xEBA4BBDEu, "again with the flashlight: what you carried first is kept");
        press("Put back my weapons");
        ticks(1);
        ck(B.loadouts == 3 && B.weapons == B.carrying && B.name == "Your weapons", "Put back my weapons gives back what you carried");
        g_note.clear();
        press("Put back my weapons");
        ticks(1);
        ck(B.loadouts == 3 && said("nothing to put back"), "and only once");
        B.loadoutR = KEROSENE_QUEUE_FULL;
        g_note.clear();
        press("Police loadout");
        ticks(1);
        B.loadoutR = KEROSENE_OK;
        g_note.clear();
        press("Put back my weapons");
        ticks(1);
        ck(said("nothing to put back"), "a loadout Kerosene refused (busy) keeps no note of your weapons");

        // Two characters: each has their own note, and gets back only what they carried.
        const std::vector<uint32_t> jasons = {0x1B06D571u, 0x99AEEB3Bu}, lucias = {0x5EF9FEC4u};
        W.who = kJason;
        B.carrying = jasons;
        press("Police loadout");
        ticks(1);
        W.who = kLucia;
        B.carrying = lucias;
        int gave = B.loadouts;
        g_note.clear();
        press("Put back my weapons");
        ticks(1);
        ck(B.loadouts == gave && said("another character"), "after a character switch, Put back never gives you the other one's weapons");
        press("Police loadout");
        ticks(1);
        press("Put back my weapons");
        ticks(1);
        ck(B.weapons == lucias && B.name == "Your weapons", "the second character's own weapons are noted and given back");
        // Switched off and on in Kerosene: the note is still there.
        shutdown();
        ck(init(&a) == 0, "off and on again");
        W.who = kJason;
        set("On duty", 1.f);
        ticks(1);
        press("Put back my weapons");
        ticks(1);
        ck(B.weapons == jasons && B.name == "Your weapons", "and the first one's come back too, even after the addon was off");

        // Kerosene refused the spot: the row is free again soon, and a slow one still counts when it comes.
        W.carExists = false;
        press("Spawn patrol vehicle");
        ticks(1);
        seconds(7);
        const int asked = B.spawns;
        press("Spawn patrol vehicle");
        ticks(1);
        ck(B.spawns == asked + 1, "a spawn that never came blocks the row for a few seconds, not twenty");
    }

    // ---- no player, dead, loading: nothing is called
    struct Case {
        const char* what;
        void (*make)();
    };
    const Case kCases[] = {
        {"no player", [] { W.player = false; }},
        {"dead", [] { W.dead = true; }},
        {"a fade", [] { W.faded = false; }},
        {"a loading screen", [] { W.loading = true; }},
        {"a character switch", [] { W.switching = true; }},
    };
    for (const Case& c : kCases) {
        calm();
        W.peds = {pedAt(3, 0), pedAt(40, 0)};
        W.wanted = 2;
        c.make();
        resetCalls();
        pressAll();
        ticks(30);
        const bool quiet = actions() == 0;
        calm();
        W.peds = {pedAt(3, 0), pedAt(40, 0)};
        W.wanted = 2;
        ticks(30);
        const bool later = bridgeCalls() == 0 && W.peds[0].handsUp == 0 && W.blips.empty() && W.wanted == 2 &&
                           callsOf(SET_PED_INTO_VEHICLE) == 0 && callsOf(SET_VEHICLE_FIXED) == 0;
        char what[160];
        std::snprintf(what, sizeof what, "%s: buttons pressed then do nothing, then or later", c.what);
        ck(quiet && later, what);
    }

    // ---- duty off undoes exactly what duty did
    calm();
    W.peds = {pedAt(3, 0), pedAt(40, 0)};
    W.maxWanted = 3;
    set("On duty", 0.f);
    ticks(2);
    set("On duty", 1.f);
    set("No wanted level on duty", 1.f);
    ticks(2);
    if (bridge) {
        press("Spawn patrol vehicle");
        ticks(1);
        W.carExists = true;
        spawned(kBuzzard, kCar);
    }
    press("Stop");
    press("Request a callout");
    seconds(1);
    const size_t marks = W.blips.size();
    set("On duty", 0.f);
    ticks(2);
    ck(marks == (bridge ? 2u : 1u) && W.blips.empty(), "duty off: the markers go");
    ck(!W.wantedOff && W.maxWanted == 3 && !W.ignored, "duty off: wanted limit (3) and police back as the game had them");
    ck(W.peds[0].untouched() && W.peds[0].cleared >= 1 && !W.peds[1].blocking, "duty off: the person stopped and the suspect are let go");
    ck(textOf("Duty") == "Off duty", "duty off: the status says so");
    resetCalls();
    ticks(600);
    ck(totalCalls() == 0, "and then nothing more runs");

    // ---- Turn Everything Off and F3's End Duty: duty off at once
    for (int way = 0; way < 2; ++way) {
        calm();
        W.peds = {pedAt(40, 0)};
        set("On duty", 1.f);
        ticks(2);
        press("Request a callout");
        ticks(1);
        const bool on = W.ignored && !W.blips.empty();
        W.loading = true;  // as the README says: these don't wait for the end of a loading screen
        ticks(2);
        const bool holds = W.ignored && !W.blips.empty();
        if (way == 0) effectsOff();
        else g_f3Actions["End Duty"].first(g_f3Actions["End Duty"].second);
        ck(on && holds && !W.ignored && W.blips.empty() && valueOf("On duty") == 0.f && g_saved["On duty"] == 0.f,
           way == 0 ? "Kerosene's Turn Everything Off: duty off at once, everything undone, in a loading screen too"
                    : "F3 > Addons > GG Police > End Duty: the same");
        W.loading = false;
        ticks(2);
    }

    // ---- shutdown removes both markers; a press after it does nothing
    calm();
    W.peds = {pedAt(40, 0)};
    W.badRemoves = 0;
    set("On duty", 1.f);
    ticks(2);
    if (bridge) {
        press("Spawn patrol vehicle");
        ticks(1);
        W.carExists = true;
        spawned(kBuzzard, kCar);
    }
    press("Request a callout");
    seconds(1);
    const size_t before = W.blips.size();
    shutdown();
    ck(before == (bridge ? 2u : 1u) && W.blips.empty() && W.badRemoves == 0 && !W.ignored && valueOf("On duty") == 0.f,
       "switched off in Kerosene: both markers removed (by their cell), duty off");
    resetCalls();
    g_note.clear();
    set("On duty", 1.f);
    pressAll();
    ck(totalCalls() == 0 && bridgeCalls() == 0 && said("switched off"), "an F9 press while GG Police is off: nothing, and it says so");
    ck(init(&a) == 0 && valueOf("On duty") == 0.f, "switched on again: starts off duty");
    ticks(2);
    ck(!W.ignored, "and nothing was applied from the press made while it was off");
    set("On duty", 1.f);
    ticks(2);
    ck(W.ignored, "and duty works again");
    shutdown();
    ck(!W.ignored, "shutdown undoes it again");

    // ---- ViceHook's reload (Insert): the addon goes with no word and a fresh copy starts: what duty left is undone
    {
        calm();
        W.maxWanted = 4;
        ck(init(&a) == 0, "on again");
        W.peds = {pedAt(40, 0)};
        set("On duty", 1.f);
        set("No wanted level on duty", 1.f);
        set("Police ignore you on duty", 1.f);
        press("Request a callout");
        seconds(1);
        const bool applied = W.maxWanted == 0 && W.wantedOff && W.ignored && !W.blips.empty();
        const std::string copy = dir + "GG-Police-reloaded.asi";
        CopyFileA(argv[2], copy.c_str(), FALSE);
        const HMODULE fresh = LoadLibraryA(copy.c_str());
        const auto init2 = fresh ? reinterpret_cast<KeroseneAddonInitFn>(reinterpret_cast<void*>(GetProcAddress(fresh, "kerosene_addon_init"))) : nullptr;
        const auto shutdown2 = fresh ? reinterpret_cast<KeroseneAddonShutdownFn>(reinterpret_cast<void*>(GetProcAddress(fresh, "kerosene_addon_shutdown"))) : nullptr;
        g_controls.clear();
        W.badRemoves = 0;
        const bool up = init2 && init2(&a) == 0;
        W.faded = false;
        ticks(40);
        const bool waits = W.maxWanted == 0;
        W.faded = true;
        ticks(40);
        ck(applied && up && waits && W.maxWanted == 4 && !W.wantedOff && !W.ignored && W.blips.empty() && W.badRemoves == 0,
           "a reload while on duty: the fresh copy puts the wanted limit, the police and the markers back, once you can play");
        resetCalls();
        ticks(60);
        ck(totalCalls() == 0, "once, and never again");
        // The same in the middle of each step of a stop: they are let go, cuffs and all, and your animation ends.
        std::string bad;
        set("Police ignore you on duty", 0.f);
        set("No wanted level on duty", 0.f);
        HMODULE last = fresh;
        auto shutdownLast = shutdown2;
        for (int st = 0; up && st < kStages; ++st) {
            const std::string next = dir + "GG-Police-reloaded-" + std::to_string(st) + ".asi";
            CopyFileA(argv[2], next.c_str(), FALSE);
            last = LoadLibraryA(next.c_str());
            if (!last) break;
            set("On duty", 1.f);
            ticks(2);
            testReloadAt(Stage(st), reinterpret_cast<KeroseneAddonInitFn>(reinterpret_cast<void*>(GetProcAddress(last, "kerosene_addon_init"))), &a, &bad);
            shutdownLast = reinterpret_cast<KeroseneAddonShutdownFn>(reinterpret_cast<void*>(GetProcAddress(last, "kerosene_addon_shutdown")));
        }
        ckf(up && last && bad.empty(), "a reload in the middle of each of %d steps: everyone is let go and you stand up%s", int(kStages), bad.c_str());
        if (shutdownLast) shutdownLast();
        // The first copy stays in memory, so a row larp still holds from it runs code that is there.
        FreeLibrary(addon);
        FreeLibrary(addon);
        HMODULE still = nullptr;
        ck(GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                              reinterpret_cast<const char*>(init), &still) && still == addon,
           "the addon's file stays loaded when ViceHook lets go of it");
        g_controls.clear();
    }

    // ---- a game build without some natives: their rows are greyed with why, and never called
    g_missing = {TASK_HANDS_UP, SET_POLICE_IGNORE_PLAYER, BLIP_ADD_FOR_COORDS};
    ck(init(&a) == 0, "loads in a game build that lacks a few natives");
    {
        bool greyed = true, open = true;
        for (const char* r : {"Stop", "Search", "Cuff and arrest", "Send off", "Request a callout", "Prompt", "Prompt keys", "How people react",
                              "Sound volume", "Police ignore you on duty", "Patrol vehicle on map"})
            if (whyOf(r).rfind("Not in this game build", 0) != 0) {
                std::printf("FAIL  %s: \"%s\"\n", r, whyOf(r).c_str());
                greyed = false;
            }
        for (const char* r : {"On duty", "No wanted level on duty", "Clear wanted level", "Let go", "Get in patrol vehicle",
                              "Repair patrol vehicle"})
            if (!whyOf(r).empty()) {
                std::printf("FAIL  %s greyed: \"%s\"\n", r, whyOf(r).c_str());
                open = false;
            }
        ck(greyed, "the rows whose natives are missing are greyed: \"Not in this game build...\"");
        ck(open, "the rows whose natives are all there stay usable");
    }
    calm();
    W.peds = {pedAt(3, 0), pedAt(40, 0)};
    resetCalls();
    setAnyway("Police ignore you on duty", 1.f);
    setAnyway("Patrol vehicle on map", 1.f);
    set("On duty", 1.f);
    ticks(2);
    pressAnyway("Stop");
    pressAnyway("Request a callout");
    seconds(2);
    ck(textOf("Duty").rfind("On duty", 0) == 0 && callsOf(SET_POLICE_IGNORE_PLAYER) == 0 && callsOf(TASK_HANDS_UP) == 0 &&
           callsOf(BLIP_ADD_FOR_COORDS) == 0 && !W.peds[0].blocking,
       "on duty there, the missing natives are never called, even when their rows are reached");
    shutdown();
    g_missing = {PLAYER_PED_ID};
    ck(init(&a) == 0, "loads in a game build without the player's natives");
    {
        bool all = true;
        for (const Control& c : g_controls)
            if (c.kind != 3 && c.why.rfind("Not in this game build", 0) != 0) all = false;
        ck(all, "without the player's natives every row is greyed");
    }
    calm();
    resetCalls();
    setAnyway("On duty", 1.f);
    pressAll();
    ticks(60);
    ck(totalCalls() == 0 && bridgeCalls() == 0, "and nothing is called, even when the rows are reached");
    shutdown();
    g_missing.clear();
    ck(init(&a) == 0 && whyOf("Stop").empty() && whyOf("On duty").empty(), "back in a full game build: the rows are usable again");
    shutdown();

    testMissingNatives(init, shutdown, &a);
    testRandom(init, shutdown, &a);
    calm();
    W.maxWanted = 5;
    ck(init(&a) == 0, "once more");
    set("On duty", 1.f);
    testFaults(bridge, init, &a);
    shutdown();

    ck(g_closest == 0, "GET_CLOSEST_VEHICLE and GET_CLOSEST_PED are never called");

    ckf(W.badCells == 0, "every native called with as many cells as natives.h has for it (%d weren't)", W.badCells);
    ckf(W.badAsks == 0, "the whole run: nothing asked of anyone who isn't there (%d)", W.badAsks);
    ckf(W.badTouches == 0, "and nothing done to anyone who is to be left alone, dead or gone (%d)", W.badTouches);
    ckf(W.badRemoves == 0 && W.badMoves == 0, "and no marker moved by a stale id or removed by a bare one");

    std::printf("%d checks, %d failed\n", g_checks, g_fails);
    // Without taking the test's own lists down first: the addon's sound thread may still be adding to them.
    std::fflush(stdout);
    std::_Exit(g_fails ? 1 : 0);
}
