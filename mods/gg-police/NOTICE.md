# Third-party material in GG Police

GG Police's own code is GPL-3.0-or-later, like the rest of ViceLarp. It builds with headers from GG Extras
(`../gg-extras`); their notices are in [GG Extras' NOTICE](../gg-extras/NOTICE.md) and repeated in short here.

## Kerosene addon API (MIT)

GG Police includes `../gg-extras/third_party/kerosene_addon.h`, Kerosene's addon header, unchanged from
[ACDevkit/Kerosene](https://github.com/ACDevkit/Kerosene) at commit `cfaa421` (0.10.1-alpha). The addon API is by
[NaVAWU](https://github.com/NaVAWU) (Kerosene pull request #30). MIT licence:
`../gg-extras/third_party/LICENSE-kerosene`.

From Kerosene, under the same licence, GG Police also takes:

- the police vehicle rows (model key and police preset hashes for the Stanier, Buffalo, Granger, Bison 1800, Buzzard,
  Lurepredator and Lowline), copied from Kerosene's `data/vehicles.txt`;
- the weapon hashes of the police loadout (Carbine Rifle, Girardi AZ1200, Service Pistol, Shocker Stun Gun, Baton,
  Flashlight), from Kerosene's weapon table (`src/weapons_default.inc`);
- the names of weapons by their hash (`police_weapons.inc`), from the same table, without its makers, calibres, balls and
  tools;
- the hashes and names of four scenario animations (`src/animations_data.inc`), and how one is played and ended
  (`src/animations.cpp`);
- how a person is told to put their hands up, flee, fight, stand, follow and get out of a vehicle, keep a task and ignore
  other events, how the aimed-at entity, a person's cash and what they carry are read, how weapons are taken by carry
  class, how a person is seated and deleted, and how the nearby lists are read safely: these follow Kerosene's
  `src/npc.cpp`, `src/animals.cpp`, `src/bodyguards.cpp`, `src/engine_vicehook.cpp`, `src/weapons.cpp`, `src/lab.cpp`,
  `src/world.cpp` and `src/game.cpp` and its research notes. The code is GG Police's own.

The bridge it calls for spawning and loadouts (`../gg-extras/larp_bridge.h`) is ViceLarp's own patch to Kerosene
(`mods/kerosene-larpcity/patches/0003-larp-bridge.patch`), MIT like the rest of Kerosene.

## ViceHook (MIT)

GG Police calls ViceHook's native caller through `../gg-extras/gg_natives.h` and links against the export list in
`../gg-extras/third_party/ViceHook-imports.def`. No ViceHook code is included. ViceHook: Copyright (c) 2026 Ethan
Aldrich, MIT, shipped with Kerosene's SDK (`sdk/vicehook`).

## NativeDB (CC BY 4.0)

The native ids and argument shapes in `police_natives.h` and in `../gg-extras/gg_natives.h` come from
the NativeDB of [ScriptHook VI](https://github.com/modpapi/scripthook-vi), licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), as carried in ViceHook's `natives.h` for game build 1.0.2.1.
Changed: entries picked and written as C++ wrappers. The licence covers only the rights its contributors hold in the
database; it grants nothing over the game or its publisher's material or trademarks.

## Sounds and names

The sounds are worked out by `police_sound.h` from its own list of tones: no recording is used. The names, records and
belongings of people are made up here (`police_person.h`).

## The game

GG Police contains no game code, data or assets, and is not affiliated with the game's developer or publisher. Vehicle
and weapon names are the ones Kerosene's lists use.
