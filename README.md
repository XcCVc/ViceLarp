# LarpCity V2 (AMD edition)

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

**ViceLarp** is an unofficial build of [LarpCity](https://github.com/larpcity/larp)
that merges the RDNA 4 fixes of [iceboerg00/larp-amd](https://github.com/iceboerg00/larp-amd)
and graphics-fidelity fixes from [Androtim/MiniXS](https://github.com/Androtim/MiniXS),
adds frame rates above 60, starts faster, and ships a launcher (`ViceLarp.exe`, called `LarpCity.exe` before).
It is tuned and tested for AMD Radeon (RX 9070 / 9070 XT, Navi 48) but runs on
every card LarpCity runs on. It is not a LarpCity release: report V2 problems
here, not upstream.

### What V2 adds

| Area | Change |
|---|---|
| **AMD / RDNA 4** | RDNA generation detected by PCI id (Navi 48 = RX 9070), driver-age warning; ports of larp-amd's fixes: split joins kept non-uniform on AMD (amdxc64 crash `c1eee35dbc50a9ef`), tile maps fenced after copies (9070 XT page fault), released render targets unpinned (frame-rate collapse after respawn at 4K), copy barriers and atomic placement budget. Mesh program `06a8af4c912176a2`, where every RX 9000 device-lost record stopped, is left out on RX 9000 by default (larp-amd a8ec6b5a; `LARP_AMD_LEAVE_OUT=off` draws it). |
| **Over 60 fps** | F10 frame-rate cap `120`, `240` and `uncap`, or `LARP_FRAME_RATE` up to 1000 / `uncap`, drive larp's frame clock (a 30 Hz sequence keeps its pace) and add 120 Hz and the display's own refresh to the modes the game sees. Every run is measured: a whole-run frame-time line (average, median, 95th / 99th / 99.9th percentiles, 1 % and 0.1 % lows, long frames) goes to `play.log` every 15 s and at exit, the launcher shows it as **Last run**, and `LARP_FRAMETIMES=1` (Graphics → Frame-time log) keeps every frame in `logs\frametimes.csv`. |
| **Faster starts** | Input held only for the pipelines the first frames draw (`LARP_PIPELINE_HOLD=drawn`), world-load pipelines kept, merged DirectStorage reads, intro skipped by default, translator cache key blind to comments, and launcher switches (controls, frame rate, window, language) no longer invalidate the warm-pipeline manifest. |
| **Launcher** | `ViceLarp.exe`: a redesigned launcher (animated sidebar, hero, stat cards, toasts; remembers its window): game folder, card and recommended console, graphics / frame rate / upscaler / frame generation / controls pages, one-click Play with live output and logs, zip-logs on a crash, NVIDIA shader-heap and Defender fixes, clear cache. A **Ready check** on the Play page (after MiniXS-Launcher's preflight) looks at the Direct3D 12 runtime, FSR / DLSS files, the game's install folder, virtual memory and disk before you start, and fetches what is missing with one click: Microsoft's Agility SDK 1.620.2 and AMD's FidelityFX SDK 2.4.0 runtime, each file checked against a pinned SHA-256. |
| **Auto-detect & Mod Manager** | The Play page scans every drive for the game on first launch (and on demand) and offers the best match in one click — a scored, budgeted walk that skips system and hidden trees. A **Mod Manager** card lists every `.dll` / `.asi` across `mods\`, `bin\mods` and `%LOCALAPPDATA%\larp\mods`, toggles each on or off with a reversible `.off` rename, rescans and opens the folder, under a trust note (mods are native code). A master **Mod Menu** switch arms the GG Engine and the mod loader together. UX adapted, with credit, from the open-source launchers [VI-Launcher](https://github.com/Benflex1/VI-Launcher) (MPL-2.0), [AmericasLauncher](https://github.com/isaac-btw/AmericasLauncher) (GPL-3.0), [Ignition](https://github.com/zro-zro-zro-zro-zro/Ignition), [VISE](https://github.com/letilav0/VISE) and [Kerosene](https://github.com/ACDevkit/Kerosene) (MIT) — ideas only, no code or assets taken. |
| **GG Engine** | An in-game menu on **F11** (or `RB` + D-pad Up on a controller): a side panel in the launcher's look, as tall as the screen, with Home (live FPS sparkline), Visuals, Performance, Camera & driving, Controller, Overlay, Favorites and Mods tabs. Every row is a real setting, changed exactly as F10 changes it (live, or flagged for the next start); pin any row with F / Y. Mods get a C interface (`include/gg_engine.h`): export `gg_mod_init` and add switches, sliders, choices, buttons and read-outs that show up in the Mods tab and are kept across runs. See [docs/gg-engine.md](docs/gg-engine.md). |
| **GG Mod** | A second in-game menu on **F9** (or `RB` + D-pad Down), separate from GG Engine and in the same side-panel look, with Player, Vehicle, Weapons, Teleport, World, Fun, Missions and Addons pages that mods fill through the same interface (`set_page`, version 2). The bundled **GG Extras** Kerosene addon fills them: god mode, never wanted, vehicle repair / power / indestructible, weapon sets, waypoint and blink teleports, time, weather, traffic, gravity, slow motion. The performance panel moved to **F2**. |
| **Kerosene, fixed** | The F3 menu, built in CI from [Kerosene](https://github.com/ACDevkit/Kerosene)'s own source (MIT, pinned commit) with LarpCity's patches (`mods/kerosene-larpcity`): ammo that sticks, no more F5 clash that stopped WASD driving, a Page Down teleport-to-waypoint key, density "None" that holds, a warning before a changed model breaks the phone or shops. Its menu and look are Kerosene's; GG Mod stays on F9. |
| **Rendering fidelity** | Fixes collected from LarpCity's open PRs and forks: wave-wide reductions, ballot reuse in replacement shaders, point-sample rounding, FinalGather native/split dispatch, zeroed pooled render targets, HDR over all outputs, tbuffer d16 packing, `v_cvt_rpi` rounding and spatial-only LOD coordinates. |
| **From MiniXS** | Ported from [Androtim/MiniXS](https://github.com/Androtim/MiniXS) (GPL-3.0-or-later), each commit naming its source: wave32 pixel/vertex ballots counted over AMD's 64-lane waves (lane counts, first lane and lanes-below no longer miss lanes 32-63), float wave prefix sums passed as signed (as DXC emits), texture-event descriptor slots remade at the drain (no black texture after a texture is placed again where one of its shape was), null view slots clear their ray-tracing structure mark (AMD faults tracing a null view), a negative ray t min clamped to +0 in the 0873f80d shadow shader, non-finite samples kept out of the water volumetrics (no NaN blotches; finite results unchanged), RX 7600M XT named RDNA 3. Checked and not taken: the RT-off ambient fallback (V2 ray traces by default; F10 → Upscaling → Ray tracing turns it off from the next start, with no stand-in lighting), MiniXS's stand-in textures and its RDNA 4 worker cap of 4. |
| **Fixes** | `larp setup` picks Series X from 16 GB (8–12 GB cards get Series S), 3 swap buffers only with frame generation (no extra input latency without it), stale docs and comments corrected. |

### Install

1. Start from a working LarpCity **AMD FULL** package (`Larp\` with `bin\`, `cache\`, `data\`). If its `bin\D3D12\` or `bin\fsr\` is missing or outdated, the launcher's Ready check fetches them.
2. Download the `vicelarp-<commit>` artifact from this repository's **Actions** tab (the latest green **CI** run on `main`) and copy its contents over `Larp\`: `ViceLarp.exe` to the root, `bin\larp.exe` and `bin\shader-replace\` into `bin\`. Keep `cache\` and `data\`.
3. Run `Larp\ViceLarp.exe`, browse to the folder with `game_scarlett_master.exe`, press **Use recommended settings**, then **PLAY**.

The `.bat` launchers keep working; [docs/v2/README-ViceLarp.txt](docs/v2/README-ViceLarp.txt) is the readme that ships in the artifact. What is proven in code and CI versus what you measure on your own card (the over-60-fps frame-clock tests, the AMD fixes) is recorded in [docs/v2/verification.md](docs/v2/verification.md).

### Build it yourself

`cargo build --release -p larp -p larpcity-launcher` on Windows with the MSVC toolchain (prerequisites under [Building from Source](#building-from-source) below). CI does the same on every push to `main` and uploads the package.

### Credits

LarpCity and its contributors (the base of V2), iceboerg00/larp-amd (RDNA 4 fixes), Androtim/MiniXS (GPL-3.0-or-later; rendering-fidelity, shader and AMD fixes, each commit names the MiniXS commit it came from), VGLALALA/vodka-rdna (GPL-3.0; frame generation's reset on an unmarked camera cut, from larp-nomesh-patch), SASKOMANDO (SAS CNF LARP LAUNCHER, GPL-3.0; whole motion vectors in fast turns, through larpcity/larp #3362 and skuza-oss/vodka), skuza-oss/vodka (GPL-3.0; skuzadev and its contributors: upload memory that waits for the next list, file pieces read where they lie, the cache write-back left out, ray query reads behind a hit, structure calls that read the title without the kernel, joined barriers, frame generation given up where its pacing thread cannot start; each commit names the vodka commit it came from), VIctory and every project LarpCity credits below. V2 stays under GPL-3.0-or-later. Not affiliated with or endorsed by the game's publisher, AMD or NVIDIA. You need your own copy of the game.

---

## Upstream LarpCity documentation

The rest of this file is LarpCity's own README, kept for its guides; where it names releases, issues or the Fluxer channel, those are LarpCity's.

**LarpCity** is a modified version of VIctory, a
compatibility layer that runs an Xbox Series title natively on Windows from
files the user supplies. LarpCity is its own project: it is not CNF's original `larp` ("CNF-Larp", the base it started from, see [Credits](#credits-contributors--license)) and not one of the other forks (`larp-amd`, `VIda-LARP`, `larp-amd-linux`, Darner, ...). A current LarpCity build shows `LarpCity vX.Y.Z` after the game's title in the window's title bar (LarpCity releases before v1.2.4 showed `larp NN fps` with no version; a build you compile yourself shows `LarpCity dev`) and writes a `LarpCity ... larp build vX.Y.Z` line to its log at start. The program and its files keep their names: `larp.exe`, the `Larp\` folder, `settings.ini` and every `LARP_*` variable.

**This repository contains no game files, code or assets.** You need your own
copy of the game. It is not affiliated with or endorsed by the game's
developer or publisher.

> **Questions, Saves & Setup Help:** Use **[GitHub Discussions (Q&A)](https://github.com/larpcity/larp/discussions)** or join **[Fluxer](https://fluxer.gg/AIsq2bg7)** (keep **GitHub Issues** for bug reports with `zip-logs`).
>
> **Want to Help Review or Contribute?** Read **[CONTRIBUTING.md](CONTRIBUTING.md)** and check the **[Maintainer & Triage Call (#909)](https://github.com/larpcity/larp/discussions/909)**.
>
> **Radicle P2P Mirror (backup if GitHub is unavailable):** **`rad:z2nvNqdyYH5xcH1zYiBKDdUS7C2cn`** — browse on **[app.radicle.xyz](https://app.radicle.xyz/nodes/iris.radicle.xyz/rad:z2nvNqdyYH5xcH1zYiBKDdUS7C2cn)** or clone directly via `rad clone rad:z2nvNqdyYH5xcH1zYiBKDdUS7C2cn` / `git clone https://iris.radicle.xyz/z2nvNqdyYH5xcH1zYiBKDdUS7C2cn.git`.

---

## Documentation Hub

| Guide | What It Covers |
|---|---|
| **[Releases — Which One Do I Download?](docs/releases.md)** | Stable vs AMD channels, FULL vs UPDATE zips, updating without recompiling shaders, verifying SHA-256 |
| **[Setup, Quick Start & Save Migration](docs/setup-and-quickstart.md)** | Required `Larp\` folder structure, `nv-profile`, VRAM presets (`series-s` vs `series-x`), laptop iGPU fix, save transfers, AmericasLauncher, larp Launcher, [MFG Unlocker + Streamline](docs/setup-and-quickstart.md#6-mfg-unlocker-and-streamline-dlss-frame-generation) |
| **[Troubleshooting, Exit Codes & Crash Offsets](docs/troubleshooting-and-crashes.md)** | Instant fixes for `-2005270523`, `-1073741819` (AMD), `-1073740791` (`WaterTarget`), `-2147483645` (`+0x3e42541`, `+0x247af2d`, etc.) |
| **[Controls, Mouse & Keyboard, DualSense & Mods](docs/controls-and-input.md)** | Raw Input mouse capture, default PC action-game keys, custom [`controls.example.ini`](docs/controls.example.ini), native DualSense USB/BT, `mods\` loader |
| **[Community FAQ (Q&A)](docs/faq.md)** | Why RAM/FPS is better (UMA), Ray Tracing & resolution defaults, 5–10 min 8 GB crash fix, Profile Inspector `victory.exe` mistake, building from source |
| **[Frame Generation](docs/frame-generation.md)** | Which generator works on which card, and the OptiScaler + MFG Unlocker setup for RTX 20/30 (2x–6x; method by maraciuca and ProcyonVan) |
| **[CLI & Environment Variables Reference](docs/environment-variables.md)** | Every `larp.exe` command and `LARP_*` environment switch |

---

## <a name="original-stock-source-vs-enhanced-fork"></a>Original Stock Source (CNF) vs. LarpCity

Both the **untouched original `larp` release (`1c2a608`)** and **LarpCity** (our enhanced build, the one this README describes) are preserved in this repository:

| Version | Branch / Release | Direct Source ZIP |
|---|---|---|
| **LarpCity (Recommended)** | [`main`](https://github.com/larpcity/larp/tree/main) / [**Latest Release**](https://github.com/larpcity/larp/releases/latest) | [Download LarpCity Source (.zip)](https://github.com/larpcity/larp/archive/refs/heads/main.zip) |
| **Original Stock `larp` by CNF (`1c2a608`)** | [`stock-original`](https://github.com/larpcity/larp/tree/stock-original) branch / `v1c2a608-stock-original` git tag (archive — not on the Releases page) | [Download Stock Source (.zip)](https://github.com/larpcity/larp/archive/refs/tags/v1c2a608-stock-original.zip) |

---

## 5-Step Quick Start

> **Easiest:** Download the **FULL** zip for your platform: **Windows NVIDIA** users should start with the [**latest Stable release**](https://github.com/larpcity/larp/releases/latest); **Windows AMD Radeon** and **Linux/Proton** users should check the [**Releases page**](https://github.com/larpcity/larp/releases) for their platform's latest build, including pre-releases. See [release channels](docs/releases.md#channels) before choosing a package. The FULL zip is the complete ready-to-run `Larp\` folder (`configure.cmd`, `series-s.cmd`, `series-x.cmd`, `bin\larp.exe`, `bin\dlss\`, `bin\fsr\`, `bin\D3D12\`, `bin\shader-replace\`). This is LarpCity's complete package: no CNF base package or files from another fork are needed. Extract it, run `configure.cmd` once (point it at your own game folder), then `series-x.cmd` / `series-s.cmd`. The smaller **UPDATE** zip is only for people who already have a working `Larp\` folder; use the UPDATE package for the same platform and follow that release's update instructions and shader/pipeline cache notes.

1. **Extract the FULL release zip** for a first install. For an existing installation, follow the [UPDATE steps](docs/releases.md#updating-without-recompiling-shaders).
2. **Run `configure.cmd`** and select your unpacked game folder (containing `game_scarlett_master.exe` and `.rpf` files).
3. **NVIDIA GPUs — Set Shader Heap once.** In File Explorer, Shift-right-click the extracted folder containing `configure.cmd` and select **Copy as path**. Open **Windows PowerShell as Administrator**, type `cd -LiteralPath ` (including the space), paste the quoted folder path, and press Enter. From that folder run:
   ```powershell
   .\bin\larp.exe nv-profile --mb 2048
   ```
   Use `--mb 1024` for 8–10 GB VRAM cards. Run `.\bin\larp.exe nv-profile` from the same folder to check the setting.
4. **Laptops / CPUs with Integrated Graphics:** Go to **Windows Settings > System > Display > Graphics**, add `Larp\bin\larp.exe`, and set it to **High Performance** (your dedicated GPU).
5. **Launch via `series-s.cmd`** (recommended for 8–12 GB VRAM) or **`series-x.cmd`** (16 GB+ VRAM). **Wait for the shader compilation counter at the top of the window to reach 100%** — keyboard, mouse, and controller input are intentionally held until compilation finishes!

---

## Fast Self-Diagnosis (Most Common Issues)

*(Full details and register/offset tables in **[docs/troubleshooting-and-crashes.md](docs/troubleshooting-and-crashes.md)**.)*

| Symptom / Error | Cause & Fix |
|---|---|
| **`exit -2005270523`** (`0x887A0005` after loading screen) | **GPU Device Removed.** On NVIDIA, run `& "C:\path\to\Larp\bin\larp.exe" nv-profile --mb 2048` (or `1024`) from **Admin PowerShell**. On 8 GB cards, use `series-s.cmd` and leave `stream_budget` unset in `options.ini` and, if you use F10's new look (Menu style = new), Memory → Memory budgets → Streaming budget = default (automatic — see the [setup guide](docs/setup-and-quickstart.md)'s table; a manual value replaces the automatic one and can never raise the title's budget; not yet measured on 8 GB hardware); on 10 GB cards `stream_budget = 2500` remains the manual starting point; on 12 GB cards use the 12 GB row in the [setup guide](docs/setup-and-quickstart.md) (`3000` when using Series X). |
| **`exit -1073741819`** (`0xC0000005` on **AMD RX 9060 XT / 9070 / 9070 XT**) | If the fault is in **`amdxc64.dll`** during shader compilation, update to the newest **Windows AMD** package from the **AMD Radeon [Test]** pre-release and clear `Larp\cache` before relaunching. See [release channels](docs/releases.md#channels). |
| **`exit -1073740791`** (`WaterTarget: no host copy`) | **Wrong GPU or out of VRAM.** Force `Larp\bin\larp.exe` to **High Performance** in Windows Graphics Settings (fixes laptops/iGPUs), launch `series-s.cmd`, and on 8 GB cards leave `stream_budget` unset in `options.ini` and, if you use F10's new look (Menu style = new), Memory → Memory budgets → Streaming budget = default (automatic — see the [setup guide](docs/setup-and-quickstart.md)'s table; a manual value replaces the automatic one and can never raise the title's budget — on cards under 8 GiB a manual lower value may still be needed, below the automatic value for that card). |
| **`exit -2147483645`** (`+0x3e42541` in `crashes.log` after title screen) | **Missing texture DB file.** Verify `<game_dir>\data\ttdb\graphics\ttdb_graphics.ttpf` (`34,411,776` bytes) exists — incomplete game dumps sometimes omit the `graphics\` subfolder. |
| **`exit -2147483645`** (`+0x247af2d` at `System Init`, Frame 0) | **Custom output resolution assert.** **Fixed in [v4+](https://github.com/larpcity/larp/releases/latest)** (`2560x1440`, `1920x1080`, `1664x936`, `1280x720` now launch cleanly via legacy UI layout + 2 MiB-aligned UI pool sizing). On older builds, delete `resolution = ...` from `settings.ini`. |
| **`Error: no replacement shaders: none of these folders exists`** | You ran `larp.exe` outside the full Larp package. Place `larp.exe` inside **`Larp\bin\`** next to `shader-replace\`, `dlss\`, and `fsr\`, and launch via `series-s.cmd` / `series-x.cmd`. |
| **Keyboard / Mouse / Controller doesn't respond at startup** | Wait for the pipeline compilation bar at the top of the screen to finish! For DualSense/controllers, also **close Steam and DS4Windows** so they don't hijack the controller. |
| **Where is `controls.ini`? / How to transfer Darner saves?** | `controls.ini` is optional — copy [`docs/controls.example.ini`](docs/controls.example.ini) to `Larp\controls.ini` to customize keys. For saves, copy **both** `saves\` and `storage\` into `Larp\data\7952987A\` ([guide](docs/setup-and-quickstart.md#4-migrating-game-saves-darner--victory--foxhound--larp)). |
| **Missing voice audio on phone calls** | **Fixed in [`v2026.12.05-enhanced-v5`](https://github.com/larpcity/larp/releases/latest) and later releases** — ported `DECODE_CONVERT_OPUS` + `CONVERT_PCM` sample-rate conversion (`xapu.dll`) and XMA2 overlap carry/resume (`acphal.dll`). Update `Larp\bin\larp.exe` to the latest release. |

---

## Reporting Bugs (`larp zip-logs`)

If you hit an issue not covered above, generate a log archive. Before sharing, check file names and contents for personal information. The tool masks common Windows and Linux profile paths in text.

```powershell
& "C:\path\to\Larp\bin\larp.exe" zip-logs
```

For Linux/Proton, run `./linux/run.sh --zip-logs` from the extracted Linux package root instead. Do not invoke `bin/larp.exe zip-logs` directly: the wrapper sets the Wine paths and writable Pressure Vessel mounts needed for collection.

Attach the generated `Larp\logs\larp-logs-*.zip` along with your GPU, driver version, CPU, RAM, and launcher (`series-s` / `series-x`) in **[GitHub Issues](https://github.com/larpcity/larp/issues)** or our **[Fluxer Community Channel](https://fluxer.gg/AIsq2bg7)**.

For security issues, do **not** open a public issue with exploit details; see **[SECURITY.md](SECURITY.md)** for the private reporting path and download verification.

---

## What's Added in LarpCity

For current changes and shader/pipeline cache impact, read the [release notes](https://github.com/larpcity/larp/releases) for your platform. See the [release guide](docs/releases.md) for channel selection and update instructions.

### Core Built-in Features
- **11-Language UI Localisation (`--lang` / `LARP_LANGUAGE` / `F10` Language Menu):** English, Deutsch, Français, Español, Italiano, Polski, Português (Brasil), Русский, Türkçe, 简体中文, and 繁體中文.
- **Full Mouse & Keyboard + Live `F10 → Controls` Editor (`LARP_CONTROLS=auto|mnk|pad`):** Raw Input mouse look, direct 1:1 camera, world-map mouse, full mouse-button bindings, keyboard driving toggle, and custom `controls.ini`.
- **Native DualSense / DualSense Edge / DualShock 4 HID** (USB & Bluetooth) with rumble, lightbar (`LARP_DS_LIGHTBAR`), adaptive triggers (`LARP_DS_TRIGGERS=1`), and PlayStation / PC keycap prompts (`LARP_PROMPTS=auto|playstation|keys|xbox`).
- **Upscalers & Frame Gen:** DLSS, FSR, DittoSR, MVFG, NVIDIA Streamline FG (`LARP_FG_BACKEND=streamline`, or picked automatically when `LARP_MFG_UNLOCKER=1` and the Streamline files are present), Reflex, HDR10 (`LARP_HDR=1`), live Exposure slider, and `LARP_MFG_UNLOCKER=1`. The multiplier is chosen in the MFG Unlocker menu (Backspace by default), not only in `F10`. Setup: [docs/setup-and-quickstart.md](docs/setup-and-quickstart.md#6-mfg-unlocker-and-streamline-dlss-frame-generation).
- **Built-in Tools:** `larp nv-profile` (auto NVIDIA shader heap without Profile Inspector), `larp zip-logs` (sanitized log packager), startup hardware/driver advisor, `mods\` DLL/ASI loader, and `LARP_TRAINER=1`.

---

### Quick-Reference Controls & Hotkeys

| Key | Action |
|---|---|
| `F10` | Open in-game Settings, Language & live Controls editor |
| `F7` | Toggle First-Person camera view |
| `Backspace` | Open MFG Unlocker multiplier menu (when `LARP_MFG_UNLOCKER=1`) |

### Common Issues & Quick Fixes

- **Game fails to launch (`MSVCP140.dll` / `VCRUNTIME140.dll` missing):** Install the [Visual C++ 2015–2022 x64 Redistributable](https://aka.ms/vs/17/release/vc_redist.x64.exe).
- **Black 3D screen on NVIDIA (`series-s`):** Ensure the `dlss\` folder is present next to `larp.exe` (or set `LARP_UPSCALER=dlss` with `LARP_DLSS_PATH`).
- **Slow cold shader compilation / stutter:** Add a Windows Defender exclusion for your pipeline cache directory (`LARP_PIPELINE_CACHE_DIR`), or use the optional Defender cache exclusion `.bat` included in the release.


## Building from Source

Requirements: Windows 10/11 x64, Rust through [rustup](https://rustup.rs) (it installs the version pinned in `rust-toolchain.toml`), Visual Studio 2022 C++ Build Tools, and Windows 10/11 SDK (`dxc.exe`).

```powershell
cargo test --workspace
cargo build --release -p larp
# Then copy target\release\larp.exe into your Larp\bin\ folder!
```

### Building for a CPU without AVX-512

rustc targets generic x86-64 by default. If your build picks up host-native codegen instead — for example `$env:RUSTFLAGS = '-C target-cpu=native'`, or the same in a user-level `.cargo\config.toml` — the `.exe` uses every instruction of the CPU that builds it. Built that way on a CPU with AVX-512 (Ryzen 7000 and newer, Intel 11th-gen desktop), it stops on an AVX2-only CPU with `0xC000001D` (invalid instruction) before it writes a log. Pin the AVX2 baseline when the build must also start on those CPUs:

```powershell
$previous = $env:RUSTFLAGS
$env:RUSTFLAGS = "$previous -C target-cpu=x86-64-v3"
cargo build --release -p larp
$env:RUSTFLAGS = $previous
```

Cargo reads `CARGO_ENCODED_RUSTFLAGS` in preference to `RUSTFLAGS`, so if you already set it, append the flag there instead. Each Cargo-encoded argument is separated by the unit separator `0x1f` (`[char]0x1f` in PowerShell), and `-C` and its value are two arguments:

```powershell
$sep = [char]0x1f
$baseline = "-C${sep}target-cpu=x86-64-v3"
$previousEncoded = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS =
    if ($previousEncoded) { "$previousEncoded$sep$baseline" } else { $baseline }
cargo build --release -p larp
$env:CARGO_ENCODED_RUSTFLAGS = $previousEncoded
```

`x86-64-v3` is a stricter baseline than AVX2 alone: rustc enables BMI1, F16C, LZCNT, MOVBE, POPCNT, CMPXCHG16B, XSAVE and the SSE4.x family on top of AVX2, BMI2 and FMA ([the full baseline](https://en.wikipedia.org/wiki/X86-64#Microarchitecture_levels)). Every Intel CPU from Haswell (2013) and every AMD CPU from Excavator (2015) has the whole baseline. Changing the rustc flags changes Cargo's fingerprints, so the next build without them recompiles the workspace.

One consequence of setting either variable (the manual recipes above and the script below all do): Cargo gives `CARGO_ENCODED_RUSTFLAGS` precedence over `RUSTFLAGS`, and either over `build.rustflags` set in a config file. While one of the variables is set, rustflags from config files — this repo's `.cargo\config.toml` or a user-level one, including linker arguments and `--cfg` flags — therefore do not reach rustc for those builds. Flags already in the variables themselves are preserved (the baseline is appended to them) and both variables are restored afterwards; a flag that lives only in a config file must be moved into `RUSTFLAGS` (or the encoded variable) for such a build, or it applies again only from the next build without them.

Target overrides in those variables do not combine cleanly with the appended baseline. A `-C target-feature` that enables a feature above x86-64-v3 survives it — `rustc --print cfg -C target-feature=+avx512f -C target-cpu=x86-64-v3` still reports `avx512f` — so the artifact would require AVX-512 and stop with `0xC000001D` on CPUs without it, the very failure this section prevents. A negation (`-C target-feature=-avx2`) drops a baseline feature, and a caller `-C target-cpu` is replaced by the appended baseline. Remove target-feature and target-cpu overrides from the variables when the artifact must run on every v3 CPU.

`tools\build-windows-x86-64-v3.ps1` does the same for `larp.exe` and the diagnostics build, for Intel and AMD CPUs alike:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\build-windows-x86-64-v3.ps1
```

It writes `target\x86-64-v3\larp.exe` and `larp-diag.exe`, and keeps the caller's `RUSTFLAGS`. Copy them into `Larp\bin\`.

### Running a source build in place

`cargo build --release -p larp` makes `target\release\larp.exe` and compiles the replacement shaders into `target\shader-replace\`, which `target\release\larp.exe` finds on its own. The other runtime files are redistributable SDK files that are not in this repository; they come with the **FULL** release package. Copying `larp.exe` into a FULL package's `Larp\bin\` (above) gives it all of them. To run `target\release\larp.exe` where it was built, give it each piece:

| Runtime piece | Where `larp.exe` looks | For `target\release\larp.exe` |
|---|---|---|
| Replacement shaders | `LARP_SHADER_REPLACE`, else `shader-replace\` beside `larp.exe`, else the build tree's `target\shader-replace` | Nothing to do: `target\release\larp.exe` finds `target\shader-replace` on its own (#1897). With a custom `CARGO_TARGET_DIR`, set `LARP_SHADER_REPLACE` to that folder's `shader-replace`. Do not point it at `shaders\replace\`: those are the HLSL sources, and every file there is refused. |
| Agility SDK (D3D12 runtime) | `D3D12\D3D12Core.dll` beside `larp.exe` | Copy the package's `bin\D3D12\` folder to `target\release\D3D12\`, or take `D3D12Core.dll` and `d3d12SDKLayers.dll` from `build\native\bin\x64\` of the NuGet package [`Microsoft.Direct3D.D3D12` 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2) (the version `apps/larp/src/agility.rs` asks for). Without it, larp runs on Windows' own D3D12 runtime, logs `D3D12 runtime: asking Windows for SDK version ... (no D3D12\D3D12Core.dll beside larp.exe)`, and byte-offset buffer views are off. |
| DLSS | `LARP_DLSS_PATH`, else `dlss\` beside `larp.exe` | Copy the package's `bin\dlss\` to `target\release\dlss\`, or set `LARP_DLSS_PATH` to it. |
| FSR | `LARP_FSR_PATH`, else `fsr\` beside `larp.exe` | Copy the package's `bin\fsr\` to `target\release\fsr\`, or set `LARP_FSR_PATH` to it. With neither, FSR is unavailable. |
| SDL3 (pads, optional) | `LARP_SDL_PATH`'s folder, else `SDL3.dll` beside `larp.exe` | Not in the release package. If you want it (Switch Pro, 8BitDo and generic pads), take `SDL3.dll` from an official SDL 3.4.x or newer Windows x64 release, as in [controls-and-input.md §3](docs/controls-and-input.md#3-other-controllers-via-sdl3-switch-pro-8bitdo-generic-bluetoothusb-pads). Put it in `target\release\`, or set `LARP_SDL_PATH` to its folder. A DualSense read through SDL gets no adaptive triggers or light bar effects. Without it, larp's own backend reads XInput pads and DualSense / DualShock 4 pads over HID. By default it reads the PlayStation pads only while no XInput pad is connected. `LARP_DUALSENSE=1` reads both kinds, and `LARP_DUALSENSE=0` reads no PlayStation pad. |

`larp.exe` links the Visual C++ runtime dynamically (it imports `MSVCP140.dll` and `VCRUNTIME140.dll`). Copied to a PC without the [Visual C++ 2015-2022 x64 Redistributable](https://aka.ms/vs/17/release/vc_redist.x64.exe), it will not start, so install that there first.

With no DLSS or FSR folder, nothing answers the title's upscaler and its own path runs; on NVIDIA with `series-s` that path can leave the 3D scene black (#81). Give larp the `dlss\` folder (or `LARP_UPSCALER=dlss` with `LARP_DLSS_PATH`) before reporting a black picture from a source build.

A launch from the repository root, in PowerShell:

```powershell
$env:LARP_DLSS_PATH = 'C:\path\to\dlss'      # folder with nvngx_dlss.dll
$env:LARP_UPSCALER  = 'dlss'
& .\target\release\larp.exe run "C:\path\to\game_scarlett_master.exe" --execute --console series-s
```

See **[CONTRIBUTING.md](CONTRIBUTING.md)** for PR rules, CI checks, and how to join our triage/reviewer team.

---

## Credits, Contributors & License

### Upstream Foundations
- **CNF (`larp` commit `1c2a608`, `GPL-3.0-or-later`)** — original `larp` base preserved untouched on the [`stock-original`](https://github.com/larpcity/larp/tree/stock-original) branch.
- **VIctory** by Marvisak and contributors (`GPL-3.0-or-later`); the upstream repository currently answers with a DMCA takedown notice (HTTP 451).
- **[Darner](https://github.com/tyr0nsur/Darner)** and contributors (`GPL-3.0-or-later`) for DualSense HID, button prompts, `nv-profile`, HDR10, exposure, AMD `amdxc64` fixes, phone audio, direct mouse camera, and Z-ROX controller hold.
- **XCL** by ivall and contributors (`GPL-2.0-only`) as behavioral reference; the upstream repository currently answers with a DMCA takedown notice (HTTP 451).

### Community Contributors & Maintainers
Huge thanks to everyone whose PRs, debugging, DRED/RGD captures, and hardware testing made LarpCity possible:
- **Core Reviewers, GPU, Shaders, Memory & Stability:** `@vanya890`, `@ZerefDragnee1l`, `@Kal0s-design`, `@weidana678-star`, `@snakeed`, `@erdtreefaithful`, `@yyc160`, `@kadiratesdev`, `@ambrosia-works`, `@Lakanya`, `@smacket-dev`, `@prikhi`, `@SteamEngineAmur`, `@ExzoTikStyle`, `@unluckiestly`, `@mikakod`, `@az1111mb`, `@HolyRoses`, `@DriifterSelf`, `@Logan1h`, `@iws322112`, `@rtho782`, `@kirksw`, `@talfour`, `@Sans0001010`, `@owsware`, `@Bud-Open`, **Mitto** (`drawn-pipelines.txt` hot-PSO residency design).
- **AMD RDNA Debugging, Live-Quads Breakthrough & Community Forks:** `@Dyll-Dot`, `@Skilletz-ttv`, `@Spo7ty`, `@iceboerg00` (`larp-amd`), `@Bov3rs` (`larp-amd`), `@Zelbrad` (`VIda-LARP`), `@StormicK` (`larp-amd-linux`), `@MrStuffnStuff` (`larp-amd-linux`, repository unavailable (HTTP 404)), `@Androtim` ([`Androtim/MiniXS`](https://github.com/Androtim/MiniXS), fidelity and AMD fixes ported into V2).
- **Linux / SteamOS / Proton:** `@cadae`, `@r32601366`.
- **Controls, Input, Ultrawide, UI & Localisation:** `@greedtv92`, `@IndianStalker`, `@Kassadd`, `@860776819`, `@Logard0`, `@Lynat1k`, `@Wraithstalker90`, `@H-Bole`, `@Magn-coder`, `@SheppardX`, `@Omnicrash`, `@compl3xity1337`.
- **Fluxer Community Moderators:** **Xinsys** (`Xinsys#6772`) and **NotPecunia** (`9soqko#7988`).

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).

This project doesnt touch Rockstar Games at all.
This project is protected.
This project does not offer illegal services.
This project doesnt attack or bypass any policy.
All legal.
