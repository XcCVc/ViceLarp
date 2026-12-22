# GG Police

A [Kerosene](https://github.com/ACDevkit/Kerosene) addon made for ViceLarp (LarpCity V2). It puts a **Police** page in
ViceLarp's GG Mod menu: **F9 > Addons > Police** (or **RB + D-pad Down** on a controller). On duty you can stop anyone on
the street, search them, check their ID, take their gun, arrest them, fine or warn them, tell a driver out of a vehicle,
take callouts, and bring a police vehicle and loadout.

**Not checked in game yet.** It is tested only against a made-up game (see [Tests](#tests)). Rows marked **EXP** in the
menu work in theory; [What is known to work](#what-is-known-to-work) says for each part what that rests on.

Nothing is on by default. **On duty** starts off every time, even if you left it on last time.

## A stop, press by press

On duty, a prompt at the top of the screen says whom it is about, what is known of them, and what the next press does:

| | Keyboard | Controller |
|---|---|---|
| Do what the prompt says | **Y** | **RB + D-pad right** |
| Something else (the next choice) | **N** | **RB + X** |

*Prompt keys* changes the keys (U and O, or the controller alone). While the prompt is there the game doesn't get these
presses (RB itself it does: beside a wall you may take cover). RB + D-pad left stays Kerosene's menu. *Prompt* sets when
it shows: near or aimed at (someone within 4 m, or whom you aim at within 25 m), aimed at only, or never; the rows of the
page do the same without it.

The prompt goes away, and its keys are the game's again, while the game is paused, in a shop's menu or on its map. Two
limits:

- **The phone can't be told.** Neither larp nor a native anyone has seen work here says that it is up, so the prompt stays
  then, and **Y** and **N** (or RB + D-pad right and RB + X) still go to it. Set *Prompt* to never if that gets in your way.
- **With `LARP_CONTROLS=pad`** the keyboard plays a controller, and **Y** is its Y: the game keeps that key, and the prompt
  names RB + D-pad right for it, which only a real controller presses. *Prompt keys* on **U and O** are free there. The
  pause, the shops and the map can't be told there either, nor in a game build other than 1.0.2.1.

A usual stop: **Y** they stop and put their hands up. **Y** you search them. **Y** you check their ID. Then the prompt
offers what fits: the gun first if they have one, an arrest if there is a reason, else letting them go. After an arrest:
**Y** into your vehicle if it is near, **Y** handed over.

- Up to **four people** can be stopped at once. A press is about the one you aim at, else the nearest.
- Some run, and some who carry a gun draw it. *How people react* has the shares in its names: **Calm** (all comply),
  **Normal** (15% run, 20% of those with a gun draw it; the default) or **Rough** (35% and 50%). One who runs is marked on
  your map: catch up and shout again (within 10 m it always works, farther off every other time). One who draws may give
  up at a shout, or you defend yourself.
- Work on someone needs you on foot within 3 m; walk away and it is broken off.

## What you get

| Row | What it does |
|---|---|
| Duty | How long you've been on duty and the shift's score: stops, finds, arrests, guns taken; how many people are stopped now; how far a callout's suspect is |
| Last stop | Whom you dealt with last and what was found |
| On duty | Starts your shift. Turning it off undoes everything duty changed (see below) and tells you the score |
| Prompt, Prompt keys | When the prompt shows, and its keys (above) |
| How people react | Calm, Normal or Rough (above) |
| Sound volume | The mod's own sounds, 0 to 100 (60). 0 is none |
| Stop | Whom you aim at (25 m), or the nearest within 8 m. Also a driver whose vehicle stands still (within 6 m, or aimed at): they get out. On someone who runs or draws: a shout |
| Search | 4 seconds. **Their guns, knives and cash are the real ones** they carry, asked of the game. Drugs, a pocket knife and stolen goods are made up by the mod, once per person: search again, or stop them again, and they are the same |
| Check ID | 3 seconds on the phone. A made-up name and age, and a record: clean, or wanted and for what |
| Take the gun | After a search that found one. It is really taken off them, and checked: if the game keeps it, you are told |
| Cuff and arrest | They are under arrest and stay, with their hands up, until you lead them |
| Handcuffs | **Off by default: nobody has ever tried the game's handcuffs in this build.** On, an arrest puts them in handcuffs and they stand. If the game says the cuffs didn't take, they keep their hands up instead |
| Lead them | They walk beside you. Again: they wait |
| Put in the vehicle | Into a back seat of your patrol vehicle, or of the vehicle you last drove, within 8 m. Again: they get out |
| Hand over | Into custody: they leave the street, at once from a vehicle, else once you have walked off (or after 30 seconds). You are told if it was a good arrest |
| Fine | You write it down. Paid from the cash they really carry; a ticket for the rest. Then they go |
| Warn | A word, then they go |
| Let go | Undoes the stop. With no one stopped it ends a callout |
| Send off | Let go, and they run off |
| Request a callout | Dispatch tells you how far and which way a suspect is (25 to 60 m) and marks them on your map. Get close and they run; stop them within 6 m. They are always wanted |
| No wanted level on duty | While on duty, your stars stay at 0. Off duty, the wanted limit you had comes back |
| Police ignore you on duty | While on duty, other officers leave you alone. Off duty, they don't any more |
| Clear wanted level | Drops the stars you have now (once) |
| Patrol vehicle | Stanier, Buffalo, Granger SUV, Bison pickup, Buzzard (heli), Lurepredator (boat), Lowline |
| Spawn patrol vehicle | Brings the police version of that vehicle through Kerosene's own spawner (needs the bridge, below) |
| Get in patrol vehicle | Into the driver's seat, or the first free seat, if it is within 50 m and you are on foot |
| Repair patrol vehicle | Repairs and cleans the last patrol vehicle you spawned here |
| Patrol vehicle on map | A police marker on your patrol vehicle while you are on duty |
| Melee weapon | Baton or Flashlight, for the loadout |
| Police loadout | Carbine Rifle, Girardi AZ1200, Service Pistol, Shocker Stun Gun and your melee weapon, through Kerosene's own Loadouts (needs the bridge) |
| Put back my weapons | Gives back what you carried before your first police loadout (needs the bridge) |

The stops, the callout, the patrol vehicle and the loadout need you on duty. Get in, Repair, Put back my weapons and
Clear wanted level work off duty too.

A stop ends by itself: someone with their hands up is let go after two minutes of nothing, or when you are more than 30 m
away; someone under arrest after ten minutes or 60 m; someone who runs has got away after a minute and a half or 150 m. If
they die or the game takes them away, the stop is over and nothing is done to them. A callout ends after three minutes,
when the suspect is more than 250 m away or gone, or when you go down.

In Kerosene (F3) there is a **GG Police** page under Addons, with the same **Duty** line and an **End Duty** button.

The patrol vehicle comes where Kerosene's spawner puts any vehicle: on the ground beside you, the Lurepredator boat
and the Buzzard too (the spawner has nothing special for boats). Call the boat at the water's edge and the helicopter
in the open. With Kerosene's *Despawn Previous* on (its default), a new patrol vehicle takes the last one away.

When GG Police starts it checks that this game build has every native each row needs. A row that lacks one is greyed
out with the reason ("Not in this game build (a native is missing)") and never calls it; without the player's own
natives every row is greyed out and GG Police does nothing. A larp too old to grey a row out doesn't show it at all, and
one without the prompt (GG Engine version 5) greys out *Prompt* and *Prompt keys*: the rows still do everything.

### The bridge (spawn and loadout)

Spawning the patrol vehicle and the police loadout go through Kerosene's own tested code: its vehicle spawner (with the
police preset from Kerosene's vehicle list) and its Loadouts. GG Police reaches them through a small bridge that only
the Kerosene that comes with ViceLarp has (`mods/kerosene-larpcity`, patch `0003-larp-bridge.patch`, version
`LarpCity.3`). With stock Kerosene, those five rows (the two, their two choices and *Put back my
weapons*) are greyed out with the reason ("Needs the Kerosene that comes with
ViceLarp") and GG Police never calls them. Everything else works the same with either Kerosene; people are then put in
the vehicle you last drove.

## Turning it off

Every change has a way back:

- **On duty** off: the wanted limit you had comes back, police notice you again, all map markers go, everyone stopped is
  let go (cuffs off, out of your vehicle, a driver back in theirs if it is near), your own animation ends, the prompt goes
  and the callout ends.
- **F3 > Addons > GG Police > End Duty** does the same at once.
- Kerosene's **Turn Everything Off** does the same and also switches **On duty** off in F9.
- Switching GG Police off in Kerosene's Addon Settings does the same. After ViceHook's reload (**Insert**), which takes
  the addon away with no word, the fresh copy does it as soon as you can play.
- **After three faults in half a minute Kerosene switches an addon off, and doesn't tell it.** The wanted limit, the
  police, the markers and the people then stay as they were. Switch GG Police on again in Kerosene (F3 > Addons): it
  undoes all of that as soon as you can play, and duty starts off.
- **Put back my weapons** undoes the police loadout for the character who took it (going off duty does not). Each
  character has their own note, kept until the game closes, and never gets another one's weapons. It goes as far as Kerosene's Loadouts can: it swaps only the kinds you
  carried before. A kind the police set gave you and you had none of (a long gun, say) stays, and thrown weapons are
  never taken away.
- A patrol vehicle already on its way still comes if you go off duty meanwhile. It stays in the world like any vehicle Kerosene spawns. Kerosene's own vehicle tools remove it.

What you did yourself stays done: a gun taken, a fine paid, a person handed over.

## Safety

- Nothing new is done with no player, a dead player, a fade, a loading screen or a character switch. A press made then is
  dropped (you are told), not done later. *No wanted level on duty* pauses too and picks up again after.
- **Undoing doesn't wait for that.** F3's End Duty, Turn Everything Off and switching GG Police off in Kerosene undo what
  duty changed at once, also during a loading screen, as after an unload nobody would be left to do it. Each person and
  marker is asked for first even then, and your animation is left to the game. **On duty** off in F9, and what a reload or
  a fault left, wait until you can play.
- Every handle GG Police keeps is checked again before each use: a person stopped or chased must still be alive, not a
  player, of the same model, and the street's own (not taken over by a mission since); the patrol vehicle a vehicle of the model Kerosene made; a map marker still there. One
  that fails is dropped without being touched (a marker the game dropped is made again).
- Stops and callouts leave alone animals, players, the dead, police officers, story characters, and anyone a story
  mission or scene owns. A
  driver is only told out of a vehicle that stands still on the ground.
- The game is only touched on Kerosene's own tick. F9's callbacks and the prompt's only store a flag. Nothing waits;
  nothing is allocated each frame. The sounds are made and played on a thread of their own.
- People and vehicles are read from the game's own lists of what is near you, checked before they are read, at most 64
  at a time. GG Police never uses the "closest ped / closest vehicle" natives, which can crash while the world loads.
- The natives no one has seen work on a person of the street (below) are watched. If one faults while GG Police calls it,
  Kerosene catches that, and GG Police doesn't call it again until it is loaded anew: with the game's next start, or by
  ViceHook's reload (**Insert**), whose fresh copy tries it again. The stop goes on without it, and a row that needs it is
  greyed out ("It faulted in this game"). That is all the watching does: a native that comes back and
  upsets the game a moment later, on another of its threads, can still crash it. That is why the handcuffs, which nobody
  has ever called in this build, have a row of their own that starts off.
- After a fault anywhere else, the stops and the callout are over and undone, so it can't come back every frame.
- Off duty, with no row pressed, GG Police calls no native at all.
- If GG Police is switched off in Kerosene, pressing its rows only says so. If Kerosene hasn't run it for three seconds
  (switched off after faults, or the game stands still), a press says that, and the rows are greyed out with it until
  Kerosene runs it again.

## What is known to work

Everything here comes from Kerosene's source and notes, for game build 1.0.2.1. Nobody has seen GG Police itself in the
game.

| Part | What it rests on |
|---|---|
| Hands up, run away, fight, follow you, get out of a vehicle, into a seat, map markers | Kerosene does each the same way, and its notes say it works in game |
| Your animations: looking them over (*Stand Inspect*), writing (*Write Notebook*), calling it in (*Stand Cellphone*), standing guard (*Police Guard*) | The game's scenario animations, by the hashes of Kerosene's list; it plays them on you in game. How these four look beside a person is not checked |
| Standing still | Kerosene calls it; not noted as checked |
| Asking what they carry, taking a gun, their cash | The same natives work on the player. On other people they are not checked. A weapon whose name isn't in GG Police's list is not found |
| Handcuffs (off by default) | Three natives with known names and arguments that nobody has called in this game build |
| Handing over | The way Kerosene deletes a person, which works in game |

## What is not possible, and why

| Not here | Why |
|---|---|
| Making a moving driver pull over | The natives that could (halting a vehicle, a driver's short actions) have names but take numbers whose meaning in this game nobody knows. Only the driver of a vehicle that stands still is stopped |
| An arrest with a struggle or an animation for two, a pat-down | The arrest task's name is known, not what it does when the player is given it. Single animation clips can't be played in this build, only whole scenarios |
| People kneeling or lying down | Kerosene's list has kneeling scenarios, but not what each one shows |
| Voices, the game's own radio and siren sounds | The speech native takes a block of data nobody has laid out for this build, and no sound of the game's is known by name. The sounds are GG Police's own, made in memory |
| Call backup | Police in this game turn on a player with a wanted level and won't fight other police, and the dispatch natives have never been called. For guards on your side, Kerosene has F3 > Bodyguards (not police) |
| Siren and lights switch | No native with a known id switches them. The police vehicles have real sirens: use the game's own vehicle controls |
| Police motorbike | There is none in the game's vehicles (Kerosene's list has none either) |
| Jail, a drive to the station | Handing over ends an arrest where you are |
| Armour | No armour native in this game build. Kerosene's Wardrobe (F3) has a Body Armor item, which is only clothing |
| Police uniform | The story characters' wardrobe has none. Becoming a police person (F3 > Peds > Police & Law) breaks the phone, shops and missions until you change back, so GG Police doesn't offer it |

## Install

The ViceLarp zip ships `GG-Police.asi` in `extras\`. Put it next to Kerosene in the game's `Larp\mods\` folder (the
launcher's Mods page does this for you). It needs Kerosene; without Kerosene it does nothing.

## Build

- Windows (MSVC, x64 Native Tools prompt): `build.bat` makes `build\GG-Police.asi`. `build.bat test` also builds and
  runs the tests.
- Linux (mingw-w64): `./build-mingw.sh` makes `build-mingw/GG-Police.asi`.

One file is compiled, `gg_police.cpp` (the menu, duty, the vehicle, the loadout, the tick). It includes
`police_stops.inl` (the people stopped and the prompt), `police_person.h` (what is made up about them, and
`police_weapons.inc`, the names of weapons), `police_sound.h` (the sounds) and `police_natives.h` (each native with who has
called it in this game build). It uses GG Extras' headers (`../gg-extras`) and the GG Engine header
(`../../include/gg_engine.h`).

## Tests

`test/host.cpp` loads the real `GG-Police.asi` with a fake ViceHook (`../gg-extras/test/fakehook.cpp`), a fake
Kerosene, a fake GG Mod and a made-up street (`test/world.h`), and plays it. It runs twice: with stock Kerosene (no
bridge) and with the bridge (`../gg-extras/test/fakekerosene.cpp`). The street is strict: anything asked of someone who
isn't there, and anything done to someone who is dead, gone or to be left alone, fails the run. It checks, among others:

- every step of a stop, the prompt's words and presses, what each sound is, and every refusal with its reason;
- each of 14 steps broken off in 12 ways: they vanish, die, their handle is given to a thing or to someone else, or a
  mission takes them over; you die, are far away, or play someone else; a loading screen; duty ending, Turn Everything Off, F3's End Duty; and once
  more by a reload, with everyone let go by the fresh copy;
- two stops at once, one of them gone in the middle of the other's search, and four at most;
- a game build missing a native, 65 of them one at a time, with every row pressed: it is never called and all is undone;
- a native that faults: not called again by that copy, the stop goes on; any other fault: the stops are undone, also when
  the undoing faults; Kerosene switching the addon off after faults, and on again;
- 10,000 random presses while people come, go, die and change: no crash, and nothing left changed after duty;
- no player, a dead player, a fade, a loading screen or a switch: nothing in the game is changed and presses are dropped;
  only undoing at once (End Duty and the like) still runs then;
- a kept **On duty** of 1 handed back later (menu closed, or after it was put back to 0) never puts you on duty;
- off duty no native at all; on duty with no one near fewer than 90 a second (the count is printed, and that of a street
  of 80 people);
- with no bridge, the bridge rows are greyed and never called;
- duty off undoes every native it set; the closest-ped and closest-vehicle natives are never called.

On Linux: `bash test/run.sh <out dir>` with mingw-w64 and wine (set `WINE=` to your wine command if needed).
CI runs `build.bat test` on Windows.

## Licence

GPL-3.0-or-later, like the rest of ViceLarp. Third-party material: [NOTICE.md](NOTICE.md).
