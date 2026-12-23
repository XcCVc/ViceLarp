use super::*;
use crate::ui::glass::tokens::{BAY_NIGHT, TEXT, TEXT_2, TEXT_3, TIDE};

const SKIES: [Sky; 8] = [
    Sky { phase: Phase::Night, rain: false },
    Sky { phase: Phase::Dawn, rain: false },
    Sky { phase: Phase::Day, rain: false },
    Sky { phase: Phase::Dusk, rain: false },
    Sky { phase: Phase::Night, rain: true },
    Sky { phase: Phase::Dawn, rain: true },
    Sky { phase: Phase::Day, rain: true },
    Sky { phase: Phase::Dusk, rain: true },
];

fn window(w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(w, h))
}

fn inputs(sky: Sky) -> Inputs {
    Inputs { sidebar: 232.0, bar: 84.0, page: 0, sky, hero: None, lights: true, scene: None, parts: None, game_running: false, reduce_motion: false, moving: true, shown: 1.0 }
}

fn tick(now: f64, touched: bool, pointer: Option<Pos2>) -> Tick {
    Tick { now, window: window(1280.0, 800.0), touched, pointer, focused: true, minimized: false }
}

// ------------------------------------------------------------------ pace ---

#[test]
fn it_moves_only_in_front_with_the_game_away_motion_on_and_the_setting_on() {
    for bits in 0..32u32 {
        let bit = |n: u32| bits & (1 << n) != 0;
        let (focused, minimized, game_running, reduce_motion, moving) = (bit(0), bit(1), bit(2), bit(3), bit(4));
        let may = focused && !minimized && !game_running && !reduce_motion && moving;
        for idle in [0.0, 5.0, STILL_AFTER - 0.01, STILL_AFTER, 600.0, f32::NAN] {
            let w = Watch { focused, minimized, game_running, reduce_motion, moving, idle };
            // Moving only while used: still once nothing has been touched
            // for a few seconds.
            let want = if may && idle < STILL_AFTER { Pace::Live } else { Pace::Still };
            assert_eq!(pace(w), want, "{w:?}");
        }
    }
    assert!((5.0..=6.0).contains(&STILL_AFTER));
    // 30 frames a second while it moves, none when still.
    assert_eq!(Pace::Live.next_frame(), Some(Duration::from_secs_f32(1.0 / 30.0)));
    assert_eq!(Pace::Still.next_frame(), None);
}

/// Ticks `b` at 30 frames a second from `from` with nothing touched until
/// it is still; gives the time it stood still at.
fn rest(b: &mut Backdrop, from: f64, i: &Inputs) -> f64 {
    let mut t = from;
    while t < from + STILL_AFTER as f64 - 0.05 {
        t += 1.0 / 30.0;
        assert_eq!(b.tick(tick(t, false, Some(pos2(600.0, 400.0))), i), Pace::Live, "{t}");
    }
    t += 0.1;
    let pace = b.tick(tick(t, false, None), i);
    assert_eq!((pace, pace.next_frame()), (Pace::Still, None), "{t}");
    t
}

#[test]
fn it_stands_still_after_a_few_rested_seconds_and_wakes_at_a_touch_a_page_or_focus() {
    let mut b = Backdrop::default();
    let i = inputs(Sky::default());
    assert_eq!(b.tick(tick(0.0, true, Some(pos2(600.0, 400.0))), &i), Pace::Live);
    let t = rest(&mut b, 0.0, &i);
    // Still: no frame asked for, and the clock stands.
    let clock = b.clock;
    for k in 1..60 {
        assert_eq!(b.tick(tick(t + k as f64, false, None), &i), Pace::Still);
    }
    assert_eq!(b.clock, clock);
    // A move, or a key, and it is back at once.
    let t = t + 60.0;
    assert_eq!(b.tick(tick(t, true, Some(pos2(10.0, 10.0))), &i), Pace::Live);
    // A page picked (from the keys, say: nothing else touched): it moves,
    // the blooms gliding to the page's pose.
    let t = rest(&mut b, t, &i);
    let next = Inputs { page: 3, ..i };
    assert_eq!(b.tick(tick(t + 1.0, false, None), &next), Pace::Live);
    assert_ne!(b.turn.at(t + 1.05), pose(3), "it glides to the page");
    // The window back in front: it moves again.
    let t = rest(&mut b, t + 1.0, &next);
    assert_eq!(b.tick(Tick { focused: false, ..tick(t + 1.0, false, None) }, &next), Pace::Still);
    assert_eq!(b.tick(tick(t + 2.0, false, None), &next), Pace::Live);
    let t = rest(&mut b, t + 2.0, &next);
    // Each stop condition: still, whatever the pointer does.
    for (k, stop) in [
        Inputs { game_running: true, ..i },
        Inputs { reduce_motion: true, ..i },
        Inputs { moving: false, ..i },
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(b.tick(tick(t + 1.0 + k as f64, true, Some(pos2(5.0, 5.0))), stop), Pace::Still);
    }
    let away = Tick { focused: false, ..tick(t + 9.0, true, None) };
    assert_eq!(b.tick(away, &i), Pace::Still);
    let down = Tick { minimized: true, ..tick(t + 10.0, true, None) };
    assert_eq!(b.tick(down, &i), Pace::Still);
}

#[test]
fn its_switch_says_it_moves_while_you_use_the_window() {
    // "Moving background" means: it moves while you use the window and
    // rests after; its line says so, in one short line.
    let row = crate::ui::cmdpal::rows().iter().find(|r| r.title == "Moving background").expect("the row");
    assert!(row.about.contains("while you use"), "{}", row.about);
    assert!(row.about.chars().count() <= 60, "{} chars: {}", row.about.chars().count(), row.about);
}

#[test]
fn still_it_does_not_move_and_a_page_lands_at_once() {
    let mut b = Backdrop::default();
    let i = inputs(Sky::default());
    b.tick(tick(0.0, true, Some(pos2(640.0, 400.0))), &i);
    for f in 1..30 {
        b.tick(tick(f as f64 / 30.0, true, Some(pos2(1200.0, 100.0))), &i);
    }
    let (clock, springs) = (b.clock, b.springs);
    assert!(clock > 0.9 && springs[K_NEAR].x[0] > 0.0);
    // Still: the clock, the springs and the pose stand.
    let off = Inputs { moving: false, page: 3, ..i };
    for f in 0..60 {
        let now = 1.0 + f as f64 / 30.0;
        assert_eq!(b.tick(tick(now, true, Some(pos2(10.0, 700.0))), &off), Pace::Still);
        assert_eq!((b.clock, b.springs), (clock, springs));
        assert_eq!(b.turn.at(now), pose(3), "the page's pose at once");
    }
    // Moving again: on from where it was, with no jump.
    b.tick(tick(3.0, true, Some(pos2(10.0, 700.0))), &i);
    assert!(b.clock > clock && b.clock - clock <= 0.1 + 1e-6);
}

#[test]
fn the_clock_runs_on_real_time_not_on_frames() {
    // Thirty frames a second or a hundred and twenty: the same second.
    let run = |fps: f64| {
        let mut b = Backdrop::default();
        let i = inputs(Sky::default());
        let n = fps as usize * 3;
        for f in 0..=n {
            b.tick(tick(f as f64 / fps, true, Some(pos2(640.0, 400.0))), &i);
        }
        b.clock
    };
    assert!((run(30.0) - 3.0).abs() < 1e-3 && (run(120.0) - 3.0).abs() < 1e-3);
    // A long gap (the window was away) steps it by a tenth at most.
    let mut b = Backdrop::default();
    let i = inputs(Sky::default());
    b.tick(tick(0.0, true, None), &i);
    b.tick(tick(500.0, true, None), &i);
    assert!(b.clock <= 0.1 + 1e-6);
}

// --------------------------------------------------------------- palette ---

/// Hue in degrees (0 to 360) of a colour's channels.
fn hue(c: Color32) -> f32 {
    let (r, g, b) = (f32::from(c.r()), f32::from(c.g()), f32::from(c.b()));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 1.0 {
        return f32::NAN;
    }
    let h = if max == r {
        60.0 * ((g - b) / (max - min)).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / (max - min) + 2.0)
    } else {
        60.0 * ((r - g) / (max - min) + 4.0)
    };
    h.rem_euclid(360.0)
}

fn strongest(f: &Field) -> usize {
    (0..BLOOMS).max_by(|a, b| luma(f.blooms[*a]).total_cmp(&luma(f.blooms[*b]))).unwrap_or(0)
}

#[test]
fn each_hour_has_its_colours_from_the_skyline_and_the_accent() {
    // With Tide picked as the accent.
    let a = TIDE;
    let night = field(SKIES[0], a);
    // Night: purple, cyan and pink; no sodium bloom.
    let purple = hue(night.blooms[0]);
    assert!((260.0..320.0).contains(&purple), "{purple}");
    let cyan = hue(night.blooms[1]);
    assert!((180.0..210.0).contains(&cyan), "{cyan}");
    let pink = hue(night.blooms[2]);
    assert!((315.0..345.0).contains(&pink), "{pink}");
    assert_eq!(night.blooms[3], Color32::TRANSPARENT);
    assert!((180.0..210.0).contains(&hue(night.aurora[0])), "the aurora's foot cool");
    assert_eq!(field(SKIES[0], tokens::SODIUM).aurora[0], night.aurora[0], "whatever the accent");
    // Sunrise: warm gold leads.
    let dawn = field(SKIES[1], a);
    let lead = dawn.blooms[strongest(&dawn)];
    assert!((25.0..55.0).contains(&hue(lead)), "{lead:?}");
    assert!((25.0..55.0).contains(&hue(dawn.grid)), "{:?}", dawn.grid);
    // Day: the Play hero's sunny coast, so azure to turquoise leads, and
    // the field is blue.
    let day = field(SKIES[2], a);
    let lead = day.blooms[strongest(&day)];
    assert!((180.0..235.0).contains(&hue(lead)), "{lead:?} {}", hue(lead));
    assert!(day.sky[0].b() > day.sky[0].r() && day.sky[0].g() > night.sky[0].g());
    // Dusk: orange and magenta.
    let dusk = field(SKIES[3], a);
    assert!((25.0..45.0).contains(&hue(dusk.blooms[3])), "{}", hue(dusk.blooms[3]));
    assert!((325.0..350.0).contains(&hue(dusk.blooms[2])), "{}", hue(dusk.blooms[2]));
    // The sky is the skyline's, shaded: deep at the top, hot at the
    // horizon, the ground going down to the deepest.
    for sky in SKIES {
        let f = field(sky, a);
        for c in f.sky.iter().chain(&f.ground) {
            assert_eq!(c.a(), 255);
        }
        let l: Vec<f32> = f.sky.iter().map(|c| luminance(rgb3(*c))).collect();
        assert!(l[0] < 0.03 && l[0] < l[SKY_STOPS - 1] * 0.5, "{sky:?} {l:?}");
        assert_eq!(f.ground[1], DEEP);
        for c in f.blooms.iter().chain(&f.aurora).chain([&f.glow, &f.rays, &f.haze, &f.horizon, &f.grid]) {
            assert_eq!(c.a(), 0, "light adds");
            assert!(luma(*c) <= HORIZON_LUMA + 1.0, "{sky:?} {c:?}");
        }
        assert_eq!(f.rain.is_some(), sky.rain);
        assert_eq!(f.stars > 0.0, matches!(sky, Sky { phase: Phase::Night | Phase::Dawn | Phase::Dusk, rain: false }));
    }
    // Rain greys and dims it.
    let (dry, wet) = (field(SKIES[0], a), field(SKIES[4], a));
    assert!(luma(wet.blooms[0]) < luma(dry.blooms[0]));
    // The user's accent flows through.
    let other = Color32::from_rgb(0x9B, 0x6B, 0xFF);
    let mine = field(SKIES[0], other);
    assert_ne!(mine.blooms[1], night.blooms[1]);
    assert!((250.0..270.0).contains(&hue(mine.blooms[1])), "{}", hue(mine.blooms[1]));
    assert_eq!(mine.lights[2], light(other, LIGHT_LUMA));
    assert_eq!(mine.blooms[0], night.blooms[0]);
    for (picked, _) in tokens::ACCENTS {
        let f = field(SKIES[0], picked);
        assert!((hue(f.blooms[1]) - hue(picked)).abs() < 4.0, "{picked:?}");
        assert_eq!(f.lights[2], light(picked, LIGHT_LUMA));
    }
}

#[test]
fn light_keeps_its_hue_and_sets_its_strength() {
    let c = light(TIDE, 20.0);
    assert_eq!(c.a(), 0);
    assert!((luma(c) - 20.0).abs() < 1.0, "{c:?}");
    assert!((hue(c) - hue(TIDE)).abs() < 3.0);
    assert_eq!(light(Color32::BLACK, 20.0), Color32::TRANSPARENT);
    assert_eq!(light(TIDE, f32::NAN), Color32::TRANSPARENT);
    // Never past full.
    let c = light(Color32::from_rgb(0, 0, 40), 200.0);
    assert_eq!(c.b(), 255);
}

#[test]
fn every_colour_is_glass_s_own_and_passes_the_recolouring_unchanged() {
    let mut b = Backdrop::default();
    for (n, sky) in SKIES.into_iter().enumerate() {
        let i = Inputs { hero: Some(Rect::from_min_size(pos2(300.0, 100.0), vec2(900.0, 320.0))), ..inputs(sky) };
        b.tick(tick(n as f64 * 7.0, true, Some(pos2(100.0, 700.0))), &i);
        b.build(window(1280.0, 800.0), n as f64 * 7.0, &i, &[Cover::Text(Rect::from_min_size(pos2(300.0, 500.0), vec2(200.0, 18.0)))]);
        for m in &b.meshes {
            for v in &m.vertices {
                assert_eq!(tokens::recolour(v.color), v.color, "{sky:?} {:?}", v.color);
            }
        }
    }
}

// -------------------------------------------------------------- movement ---

#[test]
fn no_layer_shifts_past_its_depth_and_none_past_the_most() {
    let mut s = [Spring::default(); KINDS];
    let mut rng = Rng::new(9);
    let targets = [[1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [9.0, -9.0], [f32::NAN, 0.5], [f32::INFINITY, f32::NEG_INFINITY]];
    for step in 0..4000 {
        let target = if step % 7 == 0 { targets[step / 7 % targets.len()] } else { [rng.range(-1.2, 1.2), rng.range(-1.2, 1.2)] };
        let dt = match step % 5 {
            0 => 1.0 / 30.0,
            1 => 0.1,
            2 => rng.range(0.0, 0.5),
            3 => f32::NAN,
            _ => -1.0,
        };
        for k in 0..KINDS {
            s[k].step(target, dt, RATE[k]);
            let d = s[k].shift(k);
            assert!(d.x.is_finite() && d.y.is_finite());
            assert!(d.x.abs() <= DEPTH[k] + 1e-4 && d.y.abs() <= DEPTH[k] * SHIFT_Y + 1e-4, "{k}: {d:?}");
            assert!(d.length() <= MAX_SHIFT * 1.17, "{k}: {d:?}");
            assert!(d.x.abs() <= MAX_SHIFT && d.y.abs() <= MAX_SHIFT);
        }
    }
    // Deeper layers move less; the nearest the most.
    let full = Spring { x: [1.0, 1.0], v: [0.0, 0.0] };
    for k in 1..KINDS {
        assert!(full.shift(K_NEAR).x.abs() >= full.shift(k).x.abs());
    }
    assert!(full.shift(K_STARS).x.abs() < full.shift(K_FLOOR).x.abs());
    assert_eq!(full.shift(K_NEAR).x, -MAX_SHIFT, "away from the pointer");
}

#[test]
fn the_springs_ease_in_and_land_without_a_jump() {
    let mut s = Spring::default();
    let mut last = 0.0f32;
    let mut frames = 0;
    while s.x != [1.0, -0.5] {
        s.step([1.0, -0.5], 1.0 / 30.0, RATE[K_NEAR]);
        // No step is more than a small part of the way (it eases), and it
        // never goes past.
        assert!(s.x[0] - last < 0.2, "{} -> {}", last, s.x[0]);
        assert!(s.x[0] >= last && s.x[0] <= 1.0);
        last = s.x[0];
        frames += 1;
        assert!(frames < 90, "settles within three seconds");
    }
    assert_eq!(s.v, [0.0, 0.0]);
    // Then it is still: no step moves it.
    let before = s;
    s.step([1.0, -0.5], 1.0 / 30.0, RATE[K_NEAR]);
    assert_eq!(s, before);
    // Ten frames a second (rested) is as smooth.
    let mut s = Spring::default();
    s.step([1.0, 0.0], 0.1, RATE[K_NEAR]);
    assert!(s.x[0] > 0.0 && s.x[0] < 0.25, "{:?}", s.x);
}

#[test]
fn a_page_moves_the_blooms_a_little_and_settles_in_about_600_ms() {
    assert_eq!(pose(0), Pose::default());
    for a in 0..8 {
        let p = pose(a);
        assert!(p.offset.length() <= POSE_REACH + 1e-6 && (0.0..=POSE_HUE).contains(&p.hue));
        for b in 0..a {
            assert_ne!(pose(a), pose(b), "{a} {b}");
        }
    }
    const { assert!(POSE_SECS >= 0.5 && POSE_SECS <= 0.7) };
    let turn = Turn { from: pose(1), to: pose(5), since: 10.0 };
    assert_eq!(turn.at(10.0), pose(1));
    assert_eq!(turn.at(10.0 + f64::from(POSE_SECS)), pose(5));
    assert_eq!(turn.at(99.0), pose(5));
    // On its way, between the two.
    let mid = turn.at(10.2);
    assert!(mid != pose(1) && mid != pose(5));
    // Picked while moving: it glides from where it was.
    let mut b = Backdrop::default();
    let i = inputs(Sky::default());
    b.tick(tick(0.0, true, None), &i);
    b.tick(tick(0.1, true, None), &Inputs { page: 4, ..i });
    assert_eq!(b.turn.at(0.1), Pose::default());
    assert_eq!(b.turn.at(0.1 + f64::from(POSE_SECS)), pose(4));
}

// ------------------------------------------------------------------ build ---

/// The most vertices each moving layer can hold, from its fixed numbers.
fn caps() -> [usize; LAYERS] {
    let dots = 8;
    let fan = |rings: usize, step: usize| 1 + rings * AROUND / step;
    let curtain = 4 * 73;
    let haze = 3 * 41;
    let rays = 7;
    let rounded = 4 * (HALO_STEPS + 1);
    let sky = STARS * dots + BLOOMS * fan(4, 1) + 2 * curtain + haze + RAYS * rays + fan(4, 1);
    let city = TOWERS * 4 + haze + LIGHTS * (dots + fan(1, 4));
    let floor = fan(2, 1) + REFLECTION_BARS * 4 * 3 + (2 * GRID_HALF as usize + 1) * 4 * 3 + GRID_ROWS * 4 * 3 + 4 * 13 + 5 * 3 + haze;
    let near = DISCS * fan(3, 1) + DROPS * 2 * 3 + 9 * 7;
    let halo = 1 + HALO.len() * rounded;
    let cover = COVERS * (1 + 5 * rounded);
    [11 * 9, sky, city, floor, near, halo, cover]
}

#[test]
fn the_buffers_stay_bounded_and_are_kept_from_frame_to_frame() {
    let caps = caps();
    let mut b = Backdrop::default();
    let hero = Some(Rect::from_min_size(pos2(264.0, 110.0), vec2(984.0, 320.0)));
    for (w, h) in [(960.0, 640.0), (1280.0, 800.0), (2560.0, 1440.0), (3840.0, 2160.0), (64.0, 64.0)] {
        for sky in SKIES {
            let i = Inputs { hero, ..inputs(sky) };
            let mut seen = [0usize; LAYERS];
            // Two passes of the same frames: the second grows no buffer
            // (the first has made them as large as they get).
            let mut kept = [0usize; LAYERS];
            for pass in 0..2 {
                for f in 0..300 {
                    let now = (pass * 300 + f) as f64 * 0.37 + 1.0e4 * f64::from(u8::from(f % 50 == 0));
                    let p = pos2((f * 37 % 1000) as f32, (f * 53 % 700) as f32);
                    b.tick(Tick { window: window(w, h), ..tick(now, true, Some(p)) }, &i);
                    let n = f * 7 % (COVERS + 40);
                    let covered: Vec<Cover> = (0..n.min(COVERS)).map(|k| Cover::Text(Rect::from_min_size(pos2(k as f32, 9.0), vec2(40.0, 14.0)))).collect();
                    b.build(window(w, h), now, &Inputs { page: f % 8, ..i }, &covered);
                    for (k, m) in b.meshes.iter().enumerate() {
                        assert!(m.is_valid(), "{k}");
                        assert!(m.vertices.len() <= caps[k], "{k}: {} > {}", m.vertices.len(), caps[k]);
                        seen[k] = seen[k].max(m.vertices.len());
                        if pass == 1 {
                            assert_eq!(m.vertices.capacity(), kept[k], "{k} grew");
                        }
                    }
                }
                kept = std::array::from_fn(|k| b.meshes[k].vertices.capacity());
            }
            assert!(seen[1] > 0 && seen[3] > 0 && seen[5] > 0 && seen[6] > 0);
            assert!(seen[4] > DISCS * 20);
        }
    }
    // The things themselves are fixed in number, the same at every start.
    assert_eq!(things(), things());
    let t = things();
    assert_eq!((t.stars.len(), t.towers.len(), t.lights.len(), t.discs.len(), t.drops.len()), (STARS, TOWERS, LIGHTS, DISCS, DROPS));
    assert!(t.towers.iter().all(|b| b.w > 0.0 && (0.0..=1.0).contains(&b.h)));
    assert!(t.towers.last().is_some_and(|b| b.x + b.w > 1.0), "the city reaches the right edge");
}

#[test]
fn it_builds_only_what_changed() {
    let mut b = Backdrop::default();
    let i = inputs(Sky::default());
    let w = window(1280.0, 800.0);
    b.tick(tick(0.0, true, None), &i);
    assert!(b.build(w, 0.0, &i, &[]));
    assert!(!b.build(w, 0.0, &i, &[]), "nothing moved: nothing built");
    // Still frames (the window away): nothing built, whatever the time.
    for f in 1..20 {
        let now = f as f64 * 0.5;
        b.tick(Tick { focused: false, ..tick(now, true, Some(pos2(9.0, 9.0))) }, &i);
        assert!(!b.build(w, now, &i, &[]));
    }
    // The game running, the window in front and the pointer on it (the
    // play time's tick each second): nothing built, no frame asked for,
    // and only the field drawn, its lights out (kept for its return).
    let playing = Inputs { game_running: true, ..i };
    let lit: [bool; LAYERS] = std::array::from_fn(|k| b.shown(k).is_some());
    assert_eq!(lit, [true, true, true, true, true, false, false]);
    for f in 20..40 {
        let now = f as f64;
        let pace = b.tick(tick(now, true, Some(pos2(f as f32 * 30.0, 300.0))), &playing);
        assert_eq!((pace, pace.next_frame()), (Pace::Still, None));
        assert!(!b.build(w, now, &playing, &[]));
        let shown: [bool; LAYERS] = std::array::from_fn(|k| b.shown(k).is_some());
        assert_eq!(shown, [true, false, false, false, false, false, false]);
    }
    assert!(!b.build(w, 20.0, &i, &[]), "back as it was");
    assert_eq!(std::array::from_fn(|k| b.shown(k).is_some()), lit);
    // The hero scrolled: only its shade.
    let field_ptr = Arc::as_ptr(&b.meshes[1]);
    let hero = Inputs { hero: Some(Rect::from_min_size(pos2(300.0, 90.0), vec2(900.0, 320.0))), ..i };
    assert!(b.build(w, 10.0, &hero, &[]));
    assert_eq!(Arc::as_ptr(&b.meshes[1]), field_ptr);
    assert!(!b.meshes[5].is_empty());
    // The page's text moved (a scroll): only the cover under it.
    let text = [Cover::Text(Rect::from_min_size(pos2(300.0, 200.0), vec2(120.0, 18.0)))];
    assert!(b.build(w, 10.0, &hero, &text));
    assert_eq!(Arc::as_ptr(&b.meshes[1]), field_ptr);
    assert!(!b.meshes[6].is_empty());
    assert!(!b.build(w, 10.0, &hero, &text));
    // Moving: built each frame.
    b.tick(tick(10.0, true, None), &hero);
    b.tick(tick(10.1, true, None), &hero);
    assert!(b.build(w, 10.1, &hero, &text));
}

#[test]
fn a_page_with_its_own_scene_puts_the_lights_out_and_asks_no_frame() {
    let mut b = Backdrop::default();
    let i = Inputs { lights: false, bar: 0.0, ..inputs(Sky::default()) };
    let w = window(1280.0, 800.0);
    // Touched, in front, motion on: still none of it moves or is built.
    for f in 0..20 {
        let now = f as f64 * 0.1;
        let pace = b.tick(tick(now, true, Some(pos2(600.0 + f as f32, 300.0))), &i);
        assert_eq!((pace, pace.next_frame()), (Pace::Still, None), "{now}");
        b.build(w, now, &i, &[]);
        let shown: [bool; LAYERS] = std::array::from_fn(|k| b.shown(k).is_some());
        assert_eq!(shown, [true, false, false, false, false, false, false], "only the field");
    }
    // What stands on the scene has no shade under it; what is below does.
    let scene = Rect::from_min_size(pos2(232.0, 0.0), vec2(1048.0, 740.0));
    let below = Cover::Surface(Rect::from_min_size(pos2(264.0, 764.0), vec2(984.0, 200.0)));
    let mut on = vec![
        Cover::Text(Rect::from_min_size(pos2(300.0, 600.0), vec2(100.0, 18.0))),
        Cover::Surface(Rect::from_min_size(pos2(900.0, 300.0), vec2(380.0, 400.0))),
        below,
    ];
    drop_under(Some(scene), &mut on);
    assert_eq!(on, [below]);
    let mut kept = vec![below];
    drop_under(None, &mut kept);
    assert_eq!(kept, [below]);
    // Back on another page: its lights again, moving.
    let other = inputs(Sky::default());
    assert_eq!(b.tick(tick(3.0, true, None), &other), Pace::Live);
    assert!(b.build(w, 3.0, &other, &[]));
    assert!(b.shown(1).is_some());
}

#[test]
fn the_page_s_shade_comes_in_with_the_page_and_the_bar_s_stays() {
    let w = window(1280.0, 800.0);
    let i = inputs(Sky::default());
    let page_text = Cover::Text(Rect::from_min_size(pos2(300.0, 200.0), vec2(120.0, 18.0)));
    let bar_text = Cover::Text(Rect::from_min_size(pos2(300.0, 750.0), vec2(120.0, 18.0)));
    let hero = Some(Rect::from_min_size(pos2(300.0, 90.0), vec2(900.0, 320.0)));
    let darkest = |m: &Mesh, r: std::ops::Range<usize>| m.vertices[r].iter().map(|v| v.color.a()).max().unwrap_or(0);
    let mut b = Backdrop::default();
    let mut at = |shown: f32| {
        let i = Inputs { shown, hero, ..i };
        b.build(w, 0.0, &i, &[page_text, bar_text]);
        let (cover, halo) = (&b.meshes[6], &b.meshes[5]);
        let half = cover.vertices.len() / 2;
        (darkest(cover, 0..half), darkest(cover, half..cover.vertices.len()), darkest(halo, 0..halo.vertices.len()))
    };
    let (page_in, bar_in, halo_in) = at(1.0);
    assert!(page_in > 150 && bar_in > 150 && halo_in > 100, "{page_in} {bar_in} {halo_in}");
    // The page turning in, from nothing: the page's shade from none, the
    // bar's as it was.
    assert_eq!(at(0.0), (0, bar_in, 0));
    let (page_half, bar_half, halo_half) = at(0.5);
    assert!(page_half < page_in && page_half > 0 && bar_half == bar_in && halo_half < halo_in);
    assert_eq!(at(1.0), (page_in, bar_in, halo_in));
}

#[test]
fn the_cover_goes_under_text_and_the_surfaces_that_hold_it_not_the_panels() {
    let ctx = egui::Context::default();
    let mut galley = None;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        galley = Some(ui.painter().layout_no_wrap("Graphics".to_owned(), egui::FontId::proportional(15.0), TEXT));
    });
    out.textures_delta.clear();
    let Some(galley) = galley else { panic!("no text laid out") };
    let all = window(1280.0, 800.0);
    let card = Rect::from_min_size(pos2(264.0, 260.0), vec2(984.0, 92.0));
    let rect = |r: Rect, fill: Color32| Shape::Rect(egui::epaint::RectShape::filled(r, 12.0, fill));
    let text = |at: Pos2| Shape::galley(at, galley.clone(), TEXT);
    let shapes = [
        // The sidebar's and the bar's panels: no cover.
        (all, rect(Rect::from_min_size(Pos2::ZERO, vec2(232.0, 800.0)), SIDEBAR_FILL)),
        (all, rect(Rect::from_min_size(pos2(232.0, 716.0), vec2(1048.0, 84.0)), glass(BAY_NIGHT, BAR_SHOWS))),
        // A card's shadow (blurred): none; the card: one.
        (all, Shape::Rect(egui::epaint::RectShape::filled(card, 12.0, tokens::shadow(0.3)).with_blur_width(14.0))),
        (all, rect(card, tokens::GLASS)),
        // Text on the card: under the card's cover; text on the page: its own.
        (all, text(pos2(336.0, 280.0))),
        (all, Shape::Vec(vec![text(pos2(264.0, 60.0))])),
        // Too small to hold text; clipped away; an empty fill.
        (all, rect(Rect::from_min_size(pos2(500.0, 500.0), vec2(10.0, 10.0)), tokens::GLASS)),
        (Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0)), text(pos2(600.0, 600.0))),
        (all, rect(Rect::from_min_size(pos2(500.0, 500.0), vec2(200.0, 40.0)), Color32::TRANSPARENT)),
    ];
    let mut out = Vec::with_capacity(COVERS);
    let panel = vec2(1280.0 - 232.0 - 0.5, 800.0 - 0.5);
    covers(shapes.iter().map(|(clip, s)| (clip, s)), panel, &mut out);
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(out.contains(&Cover::Surface(card)));
    assert!(out.iter().any(|c| matches!(c, Cover::Text(r) if r.min.y >= 60.0 && r.min.y < 70.0)));
    // Never more than it holds.
    let many: Vec<(Rect, Shape)> = (0..COVERS + 50).map(|k| (all, text(pos2(300.0, k as f32)))).collect();
    covers(many.iter().map(|(clip, s)| (clip, s)), panel, &mut out);
    assert_eq!(out.len(), COVERS);
}

/// How dark `m` (a shade: black at some alpha) is at `at`, 0 to 1.
fn dark_at(m: &Mesh, at: Pos2) -> f32 {
    let edge = |a: Pos2, b: Pos2, p: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let mut clear = 1.0;
    for t in m.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
        let area = edge(a.pos, b.pos, c.pos);
        if area.abs() < 1e-6 {
            continue;
        }
        let (u, v, w) = (edge(b.pos, c.pos, at) / area, edge(c.pos, a.pos, at) / area, edge(a.pos, b.pos, at) / area);
        if u < 0.0 || v < 0.0 || w < 0.0 {
            continue;
        }
        clear *= 1.0 - (u * f32::from(a.color.a()) + v * f32::from(b.color.a()) + w * f32::from(c.color.a())) / 255.0;
    }
    1.0 - clear
}

#[test]
fn a_pages_text_and_cards_stand_on_one_even_column_not_a_patch_each() {
    let win = window(2560.0, 1440.0);
    let page = Rect::from_min_max(pos2(232.0, 0.0), pos2(2560.0, 1356.0));
    let zone = low_zone(win);
    let (l, r) = (876.0, 1916.0);
    let card = |y: f32, h: f32| Cover::Surface(Rect::from_min_max(pos2(l, y), pos2(r, y + h)));
    let title = Cover::Text(Rect::from_min_size(pos2(l + 2.0, 52.0), vec2(90.0, 30.0)));
    let heading = Cover::Text(Rect::from_min_size(pos2(l + 2.0, 490.0), vec2(120.0, 18.0)));
    let saved = Cover::Text(Rect::from_min_size(pos2(2480.0, 18.0), vec2(50.0, 14.0)));
    let mut m = Mesh::default();
    build_cover(&mut m, &[title, card(180.0, 260.0), heading, card(530.0, 330.0), saved], zone, page, None, 1.0);
    // The same shade under the title, under a heading and in the gap beside
    // it, all as dark as text needs.
    for (x, y) in [(l + 40.0, 60.0), (l + 40.0, 498.0), (1600.0, 498.0), (1400.0, 150.0)] {
        assert!(dark_at(&m, pos2(x, y)) >= TEXT_COVER[0] - 0.01, "{x} {y}: {}", dark_at(&m, pos2(x, y)));
    }
    assert!((dark_at(&m, pos2(l + 40.0, 498.0)) - dark_at(&m, pos2(1700.0, 498.0))).abs() < 0.01);
    // As dark as low text needs from the low zone down.
    assert!(dark_at(&m, pos2(1400.0, zone + 2.0)) >= TEXT_COVER[1] - 0.01);
    // The backdrop is clear at both edges of the page and well under the last
    // card, and nowhere between does the shade step: it is a slope, no box.
    for (x, y) in [(page.left() + 1.0, 498.0), (page.right() - 1.0, 498.0), (1400.0, page.bottom() - 1.0)] {
        assert_eq!(dark_at(&m, pos2(x, y)), 0.0, "{x} {y}");
    }
    let mut x = r;
    while x + 32.0 < page.right() {
        let (a, b) = (dark_at(&m, pos2(x, 300.0)), dark_at(&m, pos2(x + 32.0, 300.0)));
        assert!(a >= b - 0.01 && a - b < 0.12, "{x}: {a} then {b}");
        x += 32.0;
    }
    // Text away from the column keeps a shade of its own.
    assert!(dark_at(&m, pos2(2500.0, 25.0)) >= TEXT_COVER[0] - 0.01);
    // A page in parts: the shade reaches from the first to the last.
    build_cover(&mut m, &[title, card(180.0, 260.0)], zone, page, Some((620.0, 2280.0)), 1.0);
    for x in [640.0, 1400.0, 2260.0] {
        assert!(dark_at(&m, pos2(x, 300.0)) >= TEXT_COVER[0] - 0.01, "{x}");
    }
    // A strip beside a full page is as dark as the page.
    build_cover(&mut m, &[title, card(180.0, 260.0)], zone, page, Some((page.left() + 60.0, page.right() - 60.0)), 1.0);
    for x in [page.left() + 2.0, page.right() - 2.0] {
        assert!(dark_at(&m, pos2(x, 300.0)) >= TEXT_COVER[0] - 0.01, "{x}");
    }
    // And to its foot, with none of its cards among the pieces looked at (a
    // drawn keyboard alone has more than are).
    let key = Cover::Surface(Rect::from_min_size(pos2(700.0, 300.0), vec2(46.0, 46.0)));
    build_cover(&mut m, &[key], zone, page, Some((620.0, 2280.0)), 1.0);
    for y in [300.0, zone + 2.0, page.bottom() - 2.0] {
        assert!(dark_at(&m, pos2(1400.0, y)) >= TEXT_COVER[0] - 0.01, "{y}");
    }
    // It comes in with the page.
    build_cover(&mut m, &[title, card(180.0, 260.0)], zone, page, None, 0.0);
    assert_eq!(dark_at(&m, pos2(1400.0, 300.0)), 0.0);
}

// --------------------------------------------------------------- contrast ---

/// Relative luminance (WCAG) of an opaque colour.
fn luminance(c: [f32; 3]) -> f32 {
    let lin = |v: f32| {
        let v = v / 255.0;
        if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn rgb3(c: Color32) -> [f32; 3] {
    [f32::from(c.r()), f32::from(c.g()), f32::from(c.b())]
}

/// `over` (premultiplied) on an opaque `under`, as the screen blends it.
fn blend(over: Color32, under: [f32; 3]) -> [f32; 3] {
    let k = 1.0 - f32::from(over.a()) / 255.0;
    let o = rgb3(over);
    [0, 1, 2].map(|i| (o[i] + under[i] * k).min(255.0))
}

/// The backdrop drawn by hand: a sample every `STEP` points, the meshes
/// blended in their order as the screen does.
struct Canvas {
    cols: usize,
    rows: usize,
    px: Vec<[f32; 3]>,
}

const STEP: f32 = 3.0;

impl Canvas {
    fn new(window: Rect) -> Self {
        let (cols, rows) = ((window.width() / STEP) as usize, (window.height() / STEP) as usize);
        Canvas { cols, rows, px: vec![[0.0; 3]; cols * rows] }
    }

    fn at(&self, i: usize) -> Pos2 {
        // Off the grid a little, so no sample sits on a shared edge.
        pos2((i % self.cols) as f32 * STEP + 0.371, (i / self.cols) as f32 * STEP + 0.613)
    }

    fn draw(&mut self, m: &Mesh) {
        let edge = |a: Pos2, b: Pos2, p: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        for t in m.indices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
            let area = edge(a.pos, b.pos, c.pos);
            if area.abs() < 1e-6 {
                continue;
            }
            let lo = a.pos.min(b.pos).min(c.pos);
            let hi = a.pos.max(b.pos).max(c.pos);
            let x0 = ((lo.x / STEP).floor().max(0.0)) as usize;
            let y0 = ((lo.y / STEP).floor().max(0.0)) as usize;
            let x1 = ((hi.x / STEP).ceil().max(0.0) as usize).min(self.cols.saturating_sub(1));
            let y1 = ((hi.y / STEP).ceil().max(0.0) as usize).min(self.rows.saturating_sub(1));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let i = y * self.cols + x;
                    let p = self.at(i);
                    let (w0, w1) = (edge(b.pos, c.pos, p) / area, edge(c.pos, a.pos, p) / area);
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let mix = |f: fn(Color32) -> u8| w0 * f32::from(f(a.color)) + w1 * f32::from(f(b.color)) + w2 * f32::from(f(c.color));
                    let src = [mix(|c| c.r()), mix(|c| c.g()), mix(|c| c.b())];
                    let k = 1.0 - mix(|c| c.a()) / 255.0;
                    let d = &mut self.px[i];
                    for ch in 0..3 {
                        d[ch] = (src[ch] + d[ch] * k).min(255.0);
                    }
                }
            }
        }
    }
}

/// Where text sits over the backdrop, the cover under it: the sidebar
/// (its own fill); the page open; a grouped list's card on it, over the card's own
/// shadow as `depth::surface` lays it; a control's track on it (a
/// segmented control's, no shadow); and the bar at the foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Under {
    Sidebar,
    Page,
    Group,
    Control,
    Bar,
}

const UNDER: [Under; 5] = [Under::Sidebar, Under::Page, Under::Group, Under::Control, Under::Bar];

/// The sidebar's fill (as the shell has it).
const SIDEBAR_FILL: Color32 = Color32::from_rgb(0x12, 0x0F, 0x24);

/// `bg` under each panel, through the cover at its darkness for `low` (the
/// low zone) or high.
fn panel(under: Under, bg: [f32; 3], low: bool) -> [f32; 3] {
    let z = usize::from(low);
    let text = blend(tokens::shadow(TEXT_COVER[z]), bg);
    let surface = blend(tokens::shadow(SURFACE_COVER[z]), bg);
    match under {
        // The sidebar's own fill, as the shell has it (opaque).
        Under::Sidebar => blend(SIDEBAR_FILL, text),
        Under::Page => text,
        Under::Group => {
            let e = tokens::elevation(1.0);
            let shaded = blend(tokens::shadow(e.key_alpha), blend(tokens::shadow(e.ambient_alpha), surface));
            blend(tokens::GLASS, shaded)
        }
        Under::Control => blend(tokens::white(8), surface),
        Under::Bar => blend(glass(BAY_NIGHT, BAR_SHOWS), text),
    }
}

/// The text each panel holds and the least contrast each must keep. A
/// control's tertiary text is only a disabled one's (no floor for those).
fn inks(under: Under) -> &'static [(Color32, f32)] {
    const ALL: [(Color32, f32); 3] = [(TEXT, 4.5), (TEXT_2, 4.5), (TEXT_3, TERTIARY_FLOOR)];
    match under {
        Under::Control => &ALL[..2],
        _ => &ALL,
    }
}

/// For each panel, the lightest the backdrop makes it anywhere, at `clock`
/// with the layers pulled `pull`, the blooms turned for `page`; its
/// pin-point lights (stars and the far city's rooms, a point or two
/// across) left out; `asleep`, the field alone (the game running).
fn lightest(sky: Sky, accent: Color32, clock: f32, pull: [f32; 2], page: usize, asleep: bool) -> [[f32; 3]; 5] {
    let (w, h) = (1280.0, 800.0);
    let win = window(w, h);
    let mut f = field(sky, accent);
    f.stars = 0.0;
    f.lights = [Color32::TRANSPARENT; 3];
    let spring = Spring { x: pull, v: [0.0, 0.0] };
    let view = View { window: win, sidebar: 232.0, bar: 84.0, clock, shift: std::array::from_fn(|k| spring.shift(k)), pose: pose(page), field: f };
    let th = things();
    let circle = ring();
    let mut m = Mesh::default();
    let mut canvas = Canvas::new(win);
    build_base(&mut m, win, &f);
    canvas.draw(&m);
    if !asleep {
        build_sky(&mut m, &circle, &th, &view);
        canvas.draw(&m);
        build_city(&mut m, &circle, &th, &view);
        canvas.draw(&m);
        build_floor(&mut m, &circle, &view);
        canvas.draw(&m);
        build_near(&mut m, &circle, &th, &view);
        canvas.draw(&m);
    }
    let mut out = [[0.0f32; 3]; 5];
    for (i, px) in canvas.px.iter().enumerate() {
        let p = canvas.at(i);
        let regions: &[Under] = if p.x < 232.0 {
            &[Under::Sidebar]
        } else if p.y >= h - 84.0 {
            &[Under::Bar]
        } else {
            &[Under::Page, Under::Group, Under::Control]
        };
        let low = p.y >= low_zone(win) - 1.0;
        for &r in regions {
            let c = panel(r, *px, low);
            let slot = UNDER.iter().position(|u| *u == r).unwrap_or(0);
            if luminance(c) > luminance(out[slot]) {
                out[slot] = c;
            }
        }
    }
    out
}

/// The times, pulls and pages the contrast is read at: the blooms and the
/// aurora at several points of their slow paths, the layers at rest and
/// pulled to each corner.
const MOMENTS: [(f32, [f32; 2], usize); 8] = [
    (0.0, [0.0, 0.0], 0),
    (23.0, [1.0, 1.0], 1),
    (61.0, [-1.0, -1.0], 3),
    (140.0, [1.0, -1.0], 5),
    (211.0, [-1.0, 1.0], 2),
    (307.0, [0.0, 1.0], 4),
    (433.0, [1.0, 0.0], 6),
    (617.0, [-1.0, 0.0], 7),
];

#[test]
fn text_reads_over_every_panel_the_backdrop_shows_through() {
    // Before: the flat field under each panel.
    let flat = rgb3(BAY_NIGHT);
    let card = |under: Under| {
        let e = tokens::elevation(1.0);
        let shaded = blend(tokens::shadow(e.key_alpha), blend(tokens::shadow(e.ambient_alpha), flat));
        if under == Under::Group { blend(tokens::GLASS, shaded) } else { blend(tokens::white(8), flat) }
    };
    let before = [rgb3(SIDEBAR_FILL), flat, card(Under::Group), card(Under::Control), flat];
    let mut worst = [[f32::MAX; 3]; 5];
    let mut failed = Vec::new();
    for (i, sky) in SKIES.into_iter().enumerate() {
        // At each moment (each accent the player may pick, in turn), and
        // asleep while the game runs.
        let asleep = (0.0, [0.0, 0.0], 0, true);
        for (j, (clock, pull, page, asleep)) in MOMENTS.into_iter().map(|(c, p, g)| (c, p, g, false)).chain([asleep]).enumerate() {
            let light = lightest(sky, tokens::ACCENTS[(i + j) % tokens::ACCENTS.len()].0, clock, pull, page, asleep);
            for (u, bg) in light.iter().enumerate() {
                for (k, &(ink, floor)) in inks(UNDER[u]).iter().enumerate() {
                    let c = contrast(rgb3(ink), *bg);
                    worst[u][k] = worst[u][k].min(c);
                    if c < floor {
                        failed.push(format!("{sky:?} at {clock} (asleep {asleep}) {:?} ink {k}: {c:.2} on {bg:?}", UNDER[u % 5]));
                    }
                }
            }
        }
    }
    for (u, under) in UNDER.iter().enumerate() {
        let shown = inks(*under);
        let now: Vec<String> = worst[u][..shown.len()].iter().map(|c| format!("{c:.2}")).collect();
        let was: Vec<String> = shown.iter().map(|(ink, _)| format!("{:.2}", contrast(rgb3(*ink), before[u]))).collect();
        eprintln!("{under:?}: worst now {} (text / secondary / tertiary); before {}", now.join(" / "), was.join(" / "));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Tertiary text (captions, the card's line) never reached 4.5:1 on the
/// flat field either (3.4 to 3.8): it is held at the large-text floor.
const TERTIARY_FLOOR: f32 = 3.0;

#[test]
fn the_pin_point_lights_are_small_and_sit_low() {
    // What the contrast test leaves out: points no more than two across,
    // the city's under the top of its band.
    let t = things();
    assert!(t.stars.iter().chain(&t.lights).all(|d| d.size <= 2.0));
    assert!(t.lights.iter().all(|l| (0.0..=1.0).contains(&l.y)));
}

// ------------------------------------------------------------------- cost ---

/// What a frame of the backdrop costs at 1280 by 800 and 2560 by 1440:
/// building it still and moving, and egui turning it into triangles
/// (`cargo test -- --ignored --nocapture backdrop_cost`).
#[test]
#[ignore]
fn backdrop_cost() {
    for (w, h) in [(1280.0f32, 800.0f32), (2560.0, 1440.0)] {
        for sky in [SKIES[0], SKIES[4]] {
            let ctx = egui::Context::default();
            let mut times = Vec::new();
            for frame in 0..240 {
                let mut input = egui::RawInput { screen_rect: Some(window(w, h)), time: Some(frame as f64 / 30.0), ..Default::default() };
                // At rest for 120 frames (the window away), then moving
                // under a moving pointer.
                input.focused = frame >= 120;
                input.events.push(egui::Event::PointerMoved(pos2(200.0 + frame as f32 * 4.0, 300.0)));
                let mut drew = 0.0;
                let mut out = ctx.run_ui(input, |ui| {
                    let slots = Slots::reserve(ui.painter());
                    let t = std::time::Instant::now();
                    paint(ui.ctx(), ui.painter(), &slots, inputs(sky));
                    drew = t.elapsed().as_secs_f64() * 1000.0;
                });
                out.textures_delta.clear();
                let t = std::time::Instant::now();
                let prims = ctx.tessellate(out.shapes, 1.0);
                let tess = t.elapsed().as_secs_f64() * 1000.0;
                let verts: usize = prims
                    .iter()
                    .map(|p| match &p.primitive {
                        egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                        _ => 0,
                    })
                    .sum();
                times.push((drew, tess, verts));
            }
            let mean = |r: std::ops::Range<usize>, f: fn(&(f64, f64, usize)) -> f64| times[r.clone()].iter().map(f).sum::<f64>() / r.len() as f64;
            eprintln!(
                "{w}x{h} {sky:?}: still {:.3} ms (+{:.3} ms tessellate), moving {:.3} ms (+{:.3} ms tessellate), {} vertices",
                mean(5..120, |t| t.0),
                mean(5..120, |t| t.1),
                mean(125..240, |t| t.0),
                mean(125..240, |t| t.1),
                times[200].2
            );
        }
    }
}
