// GG Police's sounds. No native that plays a sound of the game's by a known name has been found in this game build, so
// these are the mod's own: short tones and clicks worked out here, played through Windows (winmm's PlaySound, from
// memory) on a thread of their own. play() only stores what is asked: nothing on the game's thread waits for a sound,
// and one asked while another plays comes after it (the newest, if several were).
#pragma once
#include <windows.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>

namespace sound {
enum Kind : int {
    kStop,    // a stop: a two-tone whistle
    kStart,   // a search or a check begins: a short blip
    kFind,    // something found: up, twice
    kGun,     // a gun found, or drawn on you: three sharp ones
    kClean,   // nothing found, or a clean record: one soft low note
    kRadio,   // calling an ID in: the radio's click and hiss
    kWanted,  // a wanted person: high and low, twice
    kCuffs,   // two ratchets of clicks
    kDone,    // a fine, a warning, let go
    kKinds
};

constexpr int kRate = 22050;
constexpr int kMaxSamples = kRate;  // none is longer than a second

struct Note {
    Kind of;
    int at, ms;      // from the sound's start
    float from, to;  // Hz, gliding; 0: hiss
    float gain;      // of full volume
};
constexpr Note kNotes[] = {
    {kStop, 0, 150, 2050.f, 2350.f, .50f},   {kStop, 190, 300, 2350.f, 2000.f, .50f},
    {kStart, 0, 60, 880.f, 880.f, .30f},
    {kFind, 0, 80, 740.f, 740.f, .40f},      {kFind, 100, 160, 1110.f, 1110.f, .40f},
    {kGun, 0, 80, 1480.f, 1480.f, .55f},     {kGun, 120, 80, 1480.f, 1480.f, .55f},
    {kGun, 240, 200, 1760.f, 1760.f, .55f},
    {kClean, 0, 180, 392.f, 330.f, .35f},
    {kRadio, 0, 18, 1500.f, 900.f, .45f},    {kRadio, 25, 330, 0.f, 0.f, .16f},
    {kRadio, 370, 18, 900.f, 1500.f, .45f},
    {kWanted, 0, 130, 988.f, 988.f, .50f},   {kWanted, 140, 130, 740.f, 740.f, .50f},
    {kWanted, 290, 130, 988.f, 988.f, .50f}, {kWanted, 430, 160, 740.f, 740.f, .50f},
    {kCuffs, 0, 12, 3200.f, 1800.f, .55f},   {kCuffs, 45, 12, 3200.f, 1800.f, .55f},
    {kCuffs, 90, 12, 3200.f, 1800.f, .55f},  {kCuffs, 135, 26, 2400.f, 1200.f, .60f},
    {kCuffs, 420, 12, 3200.f, 1800.f, .55f}, {kCuffs, 465, 12, 3200.f, 1800.f, .55f},
    {kCuffs, 510, 26, 2400.f, 1200.f, .60f},
    {kDone, 0, 90, 660.f, 660.f, .32f},      {kDone, 100, 140, 523.f, 523.f, .32f},
};

// Sound `k` at `volume` (0 to 1) into out (room for kMaxSamples, 16-bit mono at kRate); its samples. Never louder than
// full scale: the notes of a sound do not overlap by more than their ends, and the sum is held to it.
inline int render(Kind k, float volume, int16_t* out) {
    volume = volume < 0.f ? 0.f : volume > 1.f ? 1.f : volume;
    int samples = 0;
    for (const Note& n : kNotes)
        if (n.of == k) samples = (std::max)(samples, (n.at + n.ms) * kRate / 1000);
    samples = (std::min)(samples, kMaxSamples);
    std::memset(out, 0, size_t(samples) * sizeof *out);
    uint32_t hiss = 0x2545F491u;
    for (const Note& n : kNotes) {
        if (n.of != k) continue;
        const int first = n.at * kRate / 1000, len = (std::max)(1, n.ms * kRate / 1000);
        const int edge = (std::max)(1, (std::min)(len / 4, kRate * 6 / 1000));  // no click at either end
        double phase = 0.0;
        for (int i = 0; i < len && first + i < samples; ++i) {
            const float t = float(i) / float(len);
            float s;
            if (n.from <= 0.f) {
                hiss ^= hiss << 13;
                hiss ^= hiss >> 17;
                hiss ^= hiss << 5;
                s = float(int32_t(hiss)) / 2147483648.f;
            } else {
                phase += double(n.from + (n.to - n.from) * t) / kRate;
                s = float(std::sin(6.283185307179586 * phase));
            }
            const float in = (std::min)(1.f, float(i) / float(edge)), off = (std::min)(1.f, float(len - 1 - i) / float(edge));
            const float v = float(out[first + i]) + s * n.gain * in * off * volume * 32767.f;
            out[first + i] = int16_t(v < -32767.f ? -32767.f : v > 32767.f ? 32767.f : v);
        }
    }
    return samples;
}

// The sound as a WAV file in memory, for PlaySound.
struct Wav {
    char riff[4] = {'R', 'I', 'F', 'F'};
    uint32_t size = 0;
    char wave[4] = {'W', 'A', 'V', 'E'}, fmt[4] = {'f', 'm', 't', ' '};
    uint32_t fmtSize = 16;
    uint16_t pcm = 1, channels = 1;
    uint32_t rate = uint32_t(kRate), bytesPerSecond = uint32_t(kRate) * 2;
    uint16_t blockAlign = 2, bits = 16;
    char data[4] = {'d', 'a', 't', 'a'};
    uint32_t dataSize = 0;
    int16_t samples[kMaxSamples];
};
static_assert(offsetof(Wav, samples) == 44, "a WAV header is 44 bytes");

namespace detail {
inline std::atomic<int> g_next{0};  // the sound asked, + 1; 0: none
inline std::atomic<int> g_volume{0};  // percent
inline HANDLE g_wake = nullptr;
inline DWORD WINAPI loop(void*) {
    using Play = BOOL(WINAPI*)(const wchar_t*, HMODULE, DWORD);
    static Wav wav;
    Play play = nullptr;
    HMODULE m = GetModuleHandleW(L"winmm.dll");
    if (!m) m = LoadLibraryExW(L"winmm.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (m) {
        const FARPROC p = GetProcAddress(m, "PlaySoundW");
        if (p) std::memcpy(&play, &p, sizeof play);
    }
    if (!play) return 0;  // no sounds here: asked for ones are never played, and nothing else changes
    for (;;) {
        WaitForSingleObject(g_wake, INFINITE);
        const int k = g_next.exchange(0) - 1;
        const int volume = g_volume.load();
        if (k < 0 || k >= kKinds || volume <= 0) continue;
        wav.dataSize = uint32_t(render(Kind(k), float(volume) / 100.f, wav.samples)) * 2;
        wav.size = 36 + wav.dataSize;
        // SND_SYNC (on this thread only) | SND_MEMORY | SND_NODEFAULT
        play(reinterpret_cast<const wchar_t*>(&wav), nullptr, 0x0000 | 0x0004 | 0x0002);
    }
}
}  // namespace detail

// Makes the thread, once (it sleeps until the game closes: the addon's file stays loaded, keep_loaded.h).
inline void start() {
    if (detail::g_wake) return;
    detail::g_wake = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    const HANDLE t = detail::g_wake ? CreateThread(nullptr, 0, detail::loop, nullptr, 0, nullptr) : nullptr;
    if (t) CloseHandle(t);
}
inline void volume(int percent) { detail::g_volume.store(percent < 0 ? 0 : percent > 100 ? 100 : percent); }
inline void play(Kind k) {
    if (!detail::g_wake || detail::g_volume.load() <= 0) return;
    detail::g_next.store(int(k) + 1);
    SetEvent(detail::g_wake);
}
inline void forget() { detail::g_next.store(0); }
}  // namespace sound
