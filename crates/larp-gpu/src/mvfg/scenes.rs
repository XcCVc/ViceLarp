//! Scenes whose picture at any time is known, for [`super::pictures`]: a small ray caster on the processor. A frame is
//! given to the generator as the title gives it: the picture at the output size, with its edges smoothed and without
//! jitter (an upscaler's output), and depth and motion vectors at the render size, one sample a pixel, taken where the
//! frame's jitter puts it, the vectors from this frame to the one before, without the jitter.
//!
//! Time runs from 0, the older frame A, to 1, the newer one B; every body and the camera move evenly between.
//! Lengths are in meters. What the title's motion vectors do not describe (a shadow, glass, rain, what a mirror shows,
//! the interface) is in the picture alone.

pub(super) type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn mix(a: V3, b: V3, k: f32) -> V3 {
    add(scale(a, 1.0 - k), scale(b, k))
}
fn step(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The two plane distances and the vertical field of view of every scene.
pub(super) const NEAR: f32 = 0.15;
pub(super) const FAR: f32 = 7000.0;
const FOV: f32 = 0.87;

/// What a surface is painted with.
#[derive(Clone, Copy)]
pub(super) enum Paint {
    /// A road along z with lines every 6 m, on mottled ground.
    Road,
    /// A wall with windows.
    Wall(V3),
    /// One color, a little mottled.
    Plain(V3),
    /// A wheel's side: a dark tire round a bright rim of five spokes.
    Spokes,
    /// Shows what a ray thrown back from it meets.
    Mirror,
}

#[derive(Clone, Copy)]
pub(super) enum Shape {
    /// Half its size on each axis.
    Box(V3),
    /// Its radius on each axis.
    Ball(V3),
    /// A flat fence along z: half its length and height, and of every `every` meters `wide` are a board. A rail runs
    /// along its top.
    Fence { long: f32, high: f32, every: f32, wide: f32 },
}

/// A solid thing: its middle at time 0, its move to time 1, and how far it turns about its z axis by then (radians; a
/// wheel: its shape has to be round there).
#[derive(Clone, Copy)]
pub(super) struct Body {
    pub shape: Shape,
    pub at: V3,
    pub moves: V3,
    pub spin: f32,
    pub paint: Paint,
}

impl Body {
    /// Where the point of the body that is at `p` in the world at the time `t` is at the time `to`.
    fn carried(&self, p: V3, t: f32, to: f32) -> V3 {
        let own = sub(p, add(self.at, scale(self.moves, t)));
        add(add(self.at, scale(self.moves, to)), turned(own, self.spin * (to - t)))
    }
}

/// `a` turned about the z axis.
fn turned(a: V3, by: f32) -> V3 {
    let (s, c) = by.sin_cos();
    [a[0] * c - a[1] * s, a[0] * s + a[1] * c, a[2]]
}

/// A shadow on the ground, `dark` at its middle.
#[derive(Clone, Copy)]
pub(super) struct Shadow {
    pub at: [f32; 2],
    pub moves: [f32; 2],
    pub half: [f32; 2],
    pub dark: f32,
}

/// Where the camera is and looks, at time 0 and 1.
#[derive(Clone, Copy)]
pub(super) struct Path {
    pub at: [V3; 2],
    pub yaw: [f32; 2],
    pub pitch: f32,
}

#[derive(Clone)]
pub(super) struct Scene {
    pub name: &'static str,
    pub path: Path,
    pub ground: Paint,
    pub bodies: Vec<Body>,
    pub shadows: Vec<Shadow>,
    /// A pane of tinted glass (a body that covers without depth or motion of its own).
    pub glass: Option<(Body, f32)>,
    /// Rain: how far it falls from A to B.
    pub rain: Option<f32>,
    /// The interface drawn over the picture, unmoved.
    pub hud: bool,
    /// A sight's dot at the middle, unmoved: so many pixels each way.
    pub dot: i32,
    /// The picture's brightness, and its noise in 8-bit units.
    pub light: f32,
    pub noise: f32,
    /// How fast everything moved from the frame before A to A, as a share of its move from A to B.
    pub before: f32,
}

/// The camera at a time: its place and axes (right, up, forward).
struct View {
    at: V3,
    right: V3,
    up: V3,
    ahead: V3,
    /// Half the height and width of the picture a meter ahead.
    half: [f32; 2],
}

impl View {
    fn new(path: &Path, t: f32, aspect: f32) -> View {
        let yaw = path.yaw[0] + (path.yaw[1] - path.yaw[0]) * t;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = path.pitch.sin_cos();
        let ahead = [sy * cp, sp, cy * cp];
        let right = [cy, 0.0, -sy];
        let h = (FOV / 2.0).tan();
        View { at: mix(path.at[0], path.at[1], t), right, up: cross(ahead, right), ahead, half: [h * aspect, h] }
    }

    /// The direction through `at` (0 to 1 across the picture, down), one meter ahead: a distance along it is a depth.
    fn ray(&self, at: [f32; 2]) -> V3 {
        let (x, y) = ((at[0] * 2.0 - 1.0) * self.half[0], (1.0 - at[1] * 2.0) * self.half[1]);
        add(self.ahead, add(scale(self.right, x), scale(self.up, y)))
    }

    /// Where a direction from the camera is in the picture (0 to 1), and its depth.
    fn place(&self, d: V3) -> ([f32; 2], f32) {
        let z = dot(d, self.ahead);
        let k = 1.0 / z.max(1e-6);
        ([(dot(d, self.right) * k / self.half[0] + 1.0) / 2.0, (1.0 - dot(d, self.up) * k / self.half[1]) / 2.0], z)
    }
}

/// What a ray meets: the body (none: the ground; `SKY`: nothing), the depth, and the place on the body.
#[derive(Clone, Copy)]
struct Hit {
    id: usize,
    z: f32,
    at: V3,
    normal: V3,
}

pub(super) const SKY: usize = usize::MAX;
pub(super) const GROUND: usize = usize::MAX - 1;

fn meet(body: &Body, t: f32, from: V3, ray: V3) -> Option<(f32, V3, V3)> {
    let o = sub(from, add(body.at, scale(body.moves, t)));
    match body.shape {
        Shape::Box(half) => {
            let (mut near, mut far, mut axis) = (f32::NEG_INFINITY, f32::INFINITY, 0);
            for i in 0..3 {
                let inv = 1.0 / if ray[i].abs() < 1e-9 { 1e-9 } else { ray[i] };
                let (a, b) = ((-half[i] - o[i]) * inv, (half[i] - o[i]) * inv);
                let (a, b) = if a < b { (a, b) } else { (b, a) };
                if a > near {
                    (near, axis) = (a, i);
                }
                far = far.min(b);
            }
            if near > far || near < NEAR {
                return None;
            }
            let mut normal = [0.0; 3];
            normal[axis] = -ray[axis].signum();
            Some((near, add(o, scale(ray, near)), normal))
        }
        Shape::Ball(r) => {
            let (o1, d) = ([o[0] / r[0], o[1] / r[1], o[2] / r[2]], [ray[0] / r[0], ray[1] / r[1], ray[2] / r[2]]);
            let (a, b, c) = (dot(d, d), dot(o1, d), dot(o1, o1) - 1.0);
            let q = b * b - a * c;
            if q < 0.0 {
                return None;
            }
            let z = (-b - q.sqrt()) / a;
            if z < NEAR {
                return None;
            }
            let at = add(o, scale(ray, z));
            let n = [at[0] / (r[0] * r[0]), at[1] / (r[1] * r[1]), at[2] / (r[2] * r[2])];
            Some((z, at, scale(n, 1.0 / dot(n, n).sqrt())))
        }
        Shape::Fence { long, high, every, wide } => {
            let z = -o[0] / if ray[0].abs() < 1e-9 { 1e-9 } else { ray[0] };
            let at = add(o, scale(ray, z));
            let solid = at[2].rem_euclid(every) < wide || at[1] > high - 0.1;
            (z >= NEAR && at[1].abs() < high && at[2].abs() < long && solid).then_some((z, at, [-ray[0].signum(), 0.0, 0.0]))
        }
    }
}

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 13;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth noise at 1 a unit, 0 to 1.
fn noise(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy, u, v) = (fx as i32, fy as i32, step(x - fx), step(y - fy));
    let row = |j: i32| hash(ix, iy + j) * (1.0 - u) + hash(ix + 1, iy + j) * u;
    row(0) * (1.0 - v) + row(1) * v
}

/// Four octaves of noise from `rate` a meter, each gone where a pixel's `foot` (meters) would no longer show it.
fn mottle(at: [f32; 2], rate: f32, foot: f32) -> f32 {
    let (mut sum, mut share, mut f) = (0.5, 0.5, rate);
    for _ in 0..4 {
        let kept = 1.0 - step((f * foot - 0.25) * 4.0);
        sum += (noise(at[0] * f, at[1] * f) - 0.5) * share * kept;
        share *= 0.6;
        f *= 3.1;
    }
    sum.clamp(0.0, 1.0)
}

/// How much of a pixel of `foot` at `x` lies in the first `wide` of every `every`.
fn bars(x: f32, every: f32, wide: f32, foot: f32) -> f32 {
    let foot = foot.max(1e-4);
    let filled = |x: f32| (x / every).floor() * wide + (x.rem_euclid(every)).min(wide);
    ((filled(x + foot / 2.0) - filled(x - foot / 2.0)) / foot).clamp(0.0, 1.0)
}

fn color(paint: Paint, hit: &Hit, foot: f32) -> V3 {
    // On a box's side or the ground: the two axes the side runs along.
    let uv = if hit.normal[1].abs() > 0.7 {
        [hit.at[0], hit.at[2]]
    } else if hit.normal[0].abs() > 0.7 {
        [hit.at[2], hit.at[1]]
    } else {
        [hit.at[0], hit.at[1]]
    };
    let ground = |a: V3, b: V3| mix(a, b, mottle(uv, 0.7, foot));
    let base = match paint {
        Paint::Road => {
            let across = uv[0].abs();
            if across > 7.0 {
                ground([0.20, 0.30, 0.12], [0.42, 0.46, 0.22])
            } else {
                let tar = ground([0.20, 0.20, 0.22], [0.36, 0.36, 0.38]);
                let middle = (1.0 - ((across - 0.08) / foot + 0.5).clamp(0.0, 1.0)) * bars(uv[1], 6.0, 3.0, foot);
                let side = bars(across - 6.3, 100.0, 0.15, foot);
                mix(tar, [0.86, 0.84, 0.74], middle.max(side))
            }
        }
        Paint::Wall(c) => {
            let pane = bars(uv[0], 3.0, 1.6, foot) * bars(uv[1], 3.4, 1.9, foot);
            let brick = 0.85 + 0.3 * mottle(uv, 2.0, foot);
            mix(scale(c, brick), [0.16, 0.22, 0.30], pane)
        }
        Paint::Plain(c) => scale(c, 0.8 + 0.4 * mottle(uv, 1.6, foot)),
        Paint::Spokes => {
            let far = hit.at[0].hypot(hit.at[1]);
            let spoke = (hit.at[1].atan2(hit.at[0]) * 5.0).cos() > 0.2;
            if far < 0.05 || (0.21..0.25).contains(&far) || (far < 0.21 && spoke) { [0.78, 0.78, 0.80] } else { [0.05; 3] }
        }
        Paint::Mirror => [0.0; 3],
    };
    let sun = 0.62 + 0.38 * dot(hit.normal, [0.45, 0.77, -0.45]).max(0.0);
    scale(base, sun)
}

/// The frame the title gives: its picture (display-encoded, three floats a pixel, 0 to 255), and its depth and motion
/// vectors at the render size, the vectors as shares of it.
pub(super) struct Given {
    pub picture: Vec<[f32; 3]>,
    /// The picture before the interface was drawn over it.
    pub bare: Vec<[f32; 3]>,
    pub depth: Vec<f32>,
    pub vectors: Vec<[f32; 2]>,
}

/// What the generated picture at a time should be, and where it is hard.
pub(super) struct Truth {
    pub picture: Vec<[f32; 3]>,
    /// Next to where one body ends and another begins.
    pub edge: Vec<bool>,
    /// Seen in at most one of the two frames.
    pub hole: Vec<bool>,
}

/// `make` for each row of `size`, on four threads.
fn rows<T: Send + Clone + Default>(size: [u32; 2], make: impl Fn(usize, &mut [T]) + Sync) -> Vec<T> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut all = vec![T::default(); w * h];
    let next = std::sync::Mutex::new(all.chunks_mut(w).enumerate());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let Some((y, row)) = next.lock().unwrap().next() else { return };
                    make(y, row);
                }
            });
        }
    });
    all
}

impl Scene {
    fn hit(&self, view: &View, t: f32, ray: V3) -> Hit {
        let mut hit = Hit { id: SKY, z: f32::INFINITY, at: ray, normal: [0.0; 3] };
        if ray[1] < -1e-6 {
            let z = -view.at[1] / ray[1];
            if z < 2500.0 {
                hit = Hit { id: GROUND, z, at: add(view.at, scale(ray, z)), normal: [0.0, 1.0, 0.0] };
            }
        }
        for (id, body) in self.bodies.iter().enumerate() {
            if let Some((z, at, normal)) = meet(body, t, view.at, ray)
                && z < hit.z
            {
                hit = Hit { id, z, at, normal };
            }
        }
        hit
    }

    fn sky(ray: V3) -> V3 {
        let up = ray[1] / dot(ray, ray).sqrt();
        let turn = ray[0].atan2(ray[2]);
        let cloud = mottle([turn * 3.0, up * 6.0], 1.0, 0.0);
        mix(mix([0.72, 0.80, 0.90], [0.28, 0.46, 0.78], up.max(0.0).sqrt()), [0.94, 0.94, 0.95], (cloud - 0.45).max(0.0) * 1.3)
    }

    /// The light from `at` (0 to 1) of the picture at time `t`; `wide` is a sample's width there.
    fn seen(&self, view: &View, t: f32, at: [f32; 2], wide: f32) -> V3 {
        let ray = view.ray(at);
        let hit = self.hit(view, t, ray);
        let mut c = if hit.id == SKY {
            Self::sky(ray)
        } else {
            let slant = (dot(ray, hit.normal).abs() / dot(ray, ray).sqrt()).max(0.02);
            let foot = hit.z * wide * 2.0 * view.half[1] / slant.sqrt();
            let paint = if hit.id == GROUND { self.ground } else { self.bodies[hit.id].paint };
            if matches!(paint, Paint::Mirror) {
                let back = sub(ray, scale(hit.normal, 2.0 * dot(ray, hit.normal)));
                return self.reflected(add(view.at, scale(ray, hit.z)), back, t, wide * 2.0 * view.half[1]);
            }
            let painted = match hit.id {
                GROUND => hit,
                id => Hit { at: turned(hit.at, -self.bodies[id].spin * t), ..hit },
            };
            let mut c = color(paint, &painted, foot);
            if hit.id == GROUND {
                for s in &self.shadows {
                    let d = [0, 1].map(|i| ((hit.at[i * 2] - s.at[i] - s.moves[i] * t) / s.half[i]).abs());
                    let covered = (1.0 - step((d[0].max(d[1]) - 0.85) / 0.3)) * s.dark;
                    c = scale(c, 1.0 - covered);
                }
            }
            // Haze with the distance.
            mix(c, [0.66, 0.72, 0.80], 1.0 - (-hit.z / 900.0).exp())
        };
        if let Some((pane, share)) = &self.glass
            && let Some((z, ..)) = meet(pane, t, view.at, ray)
            && z < hit.z
        {
            let Paint::Plain(tint) = pane.paint else { return c };
            c = mix(c, tint, *share);
        }
        if let Some(fall) = self.rain {
            c = mix(c, [0.80, 0.84, 0.90], Self::drops(ray, fall * t, wide * 2.0 * view.half[1]) * 0.45);
        }
        scale(c, self.light)
    }

    /// What a mirror at `from` shows along `ray`, of the bodies' and the ground's own paint; `foot`: a sample's width
    /// a meter ahead.
    fn reflected(&self, from: V3, ray: V3, t: f32, foot: f32) -> V3 {
        let ahead = scale(ray, 1.0 / dot(ray, ray).sqrt());
        let behind = View { at: from, right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], ahead, half: [1.0, 1.0] };
        let hit = self.hit(&behind, t, ahead);
        let c = match hit.id {
            SKY => Self::sky(ahead),
            GROUND => color(self.ground, &hit, hit.z * foot * 4.0),
            id => color(self.bodies[id].paint, &hit, hit.z * foot),
        };
        scale(c, self.light * 0.9)
    }

    /// How much of a sample `ray` looks through is a falling drop's streak: three sheets of them round the camera,
    /// `fallen` meters down since time 0.
    fn drops(ray: V3, fallen: f32, foot: f32) -> f32 {
        let turn = ray[0].atan2(ray[2]);
        let up = ray[1] / ray[0].hypot(ray[2]);
        let one = |k: i32| {
            let far = 2.0 + 2.5 * k as f32;
            let (x, thick) = (turn * far / 0.11, (0.004f32).max(foot * far * 0.7) / 0.11);
            let column = x.floor() as i32;
            let y = (up * far + fallen) / 1.4 + hash(column, 40 + k);
            let hit = (x.rem_euclid(1.0) - 0.5).abs() < thick / 2.0 && y.rem_euclid(1.0) < 0.22 && hash(column, y.floor() as i32) > 0.35;
            f32::from(u8::from(hit))
        };
        one(0).max(one(1)).max(one(2))
    }

    /// The picture at time `t`, `samples` squared of them a pixel, before the interface and noise.
    pub(super) fn picture(&self, size: [u32; 2], t: f32, samples: u32) -> Vec<[f32; 3]> {
        let (w, h) = (size[0] as f32, size[1] as f32);
        let view = View::new(&self.path, t, w / h);
        rows(size, |y, row| {
            for (x, out) in row.iter_mut().enumerate() {
                let mut sum = [0.0; 3];
                for j in 0..samples {
                    for i in 0..samples {
                        let at = |p: usize, k: u32| p as f32 + (k as f32 + 0.5) / samples as f32;
                        let c = self.seen(&view, t, [at(x, i) / w, at(y, j) / h], 1.0 / h);
                        sum = add(sum, c.map(|v| v.clamp(0.0, 1.0)));
                    }
                }
                *out = sum.map(|v| (v / (samples * samples) as f32).powf(1.0 / 2.2) * 255.0);
            }
        })
    }

    /// The interface over `picture`: a map, a row of stars, a line of text and a sight.
    pub(super) fn interface(&self, picture: &mut [[f32; 3]], size: [u32; 2]) {
        let (w, h) = (size[0] as i32, size[1] as i32);
        let dot = self.dot;
        for (x, y) in (0..dot * dot).map(|k| (w / 2 - dot / 2 + k % dot, h / 2 - dot / 2 + k / dot)) {
            picture[(y * w + x) as usize] = [250.0, 40.0, 40.0];
        }
        if !self.hud {
            return;
        }
        let u = h as f32 / 90.0;
        let mut blend = |x: i32, y: i32, c: V3, a: f32| {
            if (0..w).contains(&x) && (0..h).contains(&y) {
                let p = &mut picture[(y * w + x) as usize];
                *p = mix(*p, c, a);
            }
        };
        let (cx, cy, r) = (14.0 * u, 74.0 * u, 11.0 * u);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d < r + 1.0 {
                    let lane = bars(dx + dy * 0.4 + 400.0, 5.0 * u, 1.2 * u, 1.0).max(bars(dy - dx * 0.4 + 400.0, 7.0 * u, 1.2 * u, 1.0));
                    let c = if d > r - u { [20.0; 3] } else { mix([70.0, 84.0, 74.0], [214.0, 214.0, 205.0], lane) };
                    blend(x, y, c, 0.9 * (r + 1.0 - d).min(1.0));
                }
            }
        }
        for k in 0..5 {
            let (sx, sy) = (w as f32 - (5.0 + 5.0 * k as f32) * u, 5.0 * u);
            for y in (sy - 2.0 * u) as i32..(sy + 2.0 * u) as i32 {
                for x in (sx - 2.0 * u) as i32..(sx + 2.0 * u) as i32 {
                    let d = (x as f32 - sx).abs() + (y as f32 - sy).abs();
                    blend(x, y, if k < 3 { [245.0, 245.0, 240.0] } else { [90.0; 3] }, (2.0 * u - d).clamp(0.0, 1.0));
                }
            }
        }
        // Letters: strokes a unit fifth wide in cells of two units.
        let (tx, ty) = (w as f32 / 2.0 - 34.0 * u, 80.0 * u);
        for y in 0..(3.0 * u) as i32 {
            for x in 0..(68.0 * u) as i32 {
                let (cell, fx) = ((x as f32 / (2.0 * u)) as i32, (x as f32 / (2.0 * u)).fract());
                let fy = y as f32 / (3.0 * u);
                let upright = fx < 0.22 || (hash(cell, 7) > 0.5 && (0.5..0.72).contains(&fx));
                let level = fx < 0.72 && ((hash(cell, 8) > 0.4 && fy < 0.14) || (hash(cell, 9) > 0.4 && (0.43..0.57).contains(&fy)) || fy > 0.86);
                if hash(cell, 6) > 0.18 && (upright || level) {
                    blend(tx as i32 + x, ty as i32 + y, [250.0; 3], 1.0);
                }
            }
        }
        for k in -(2.0 * u) as i32..=(2.0 * u) as i32 {
            blend(w / 2 + k, h / 2, [250.0; 3], 0.8);
            blend(w / 2, h / 2 + k, [250.0; 3], 0.8);
        }
    }

    /// The camera's move to the frame at `t` (0 or 1) from the one before, as the generator is given it.
    pub(super) fn between(&self, size: [u32; 2], t: f32) -> super::Between {
        let share = if t == 0.0 { self.before } else { 1.0 };
        let views = [t - share, t].map(|t| View::new(&self.path, t, size[0] as f32 / size[1] as f32));
        let map = |from: &View, to: &View| {
            // Each axis of the other camera, through this one's axes, and the way between them.
            let row = |axis: V3, wide: f32| {
                let k = 1.0 / wide;
                let of = |own: V3, wide: f32| dot(axis, own) * wide * k;
                let way = dot(axis, sub(from.at, to.at)) * k;
                [of(from.right, from.half[0]), of(from.up, from.half[1]), of(from.ahead, 1.0), way]
            };
            [row(to.right, to.half[0]), row(to.up, to.half[1]), row(to.ahead, 1.0)]
        };
        super::Between { to_before: map(&views[1], &views[0]), from_before: map(&views[0], &views[1]) }
    }

    /// What the title gives of the frame at `t` (0 or 1), rendered at `render` with `jitter` (pixels of it).
    pub(super) fn given(&self, size: [u32; 2], render: [u32; 2], t: f32, jitter: [f32; 2], samples: u32) -> Given {
        let mut bare = self.picture(size, t, samples);
        if self.noise > 0.0 {
            let seed = 77 + (t * 1000.0) as i32;
            for (i, p) in bare.iter_mut().enumerate() {
                let i = i as i32;
                // (The sum of three even ones: near a bell.)
                let grain = (0..3).map(|k| hash(i, seed + k * 31) - 0.5).sum::<f32>() * 2.0 * self.noise;
                *p = p.map(|v| (v + grain).clamp(0.0, 255.0));
            }
        }
        let mut picture = bare.clone();
        self.interface(&mut picture, size);
        let aspect = size[0] as f32 / size[1] as f32;
        // (Before A everything moved `before` times as far.)
        let share = if t == 0.0 { self.before } else { 1.0 };
        let (now, before) = (View::new(&self.path, t, aspect), View::new(&self.path, t - share, aspect));
        let (w, h) = (render[0] as f32, render[1] as f32);
        let both = rows(render, |y, row| {
            for (x, out) in row.iter_mut().enumerate() {
                let at = [(x as f32 + 0.5 - jitter[0]) / w, (y as f32 + 0.5 - jitter[1]) / h];
                let ray = now.ray(at);
                let hit = self.hit(&now, t, ray);
                let was = match hit.id {
                    SKY => ray,
                    GROUND => sub(hit.at, before.at),
                    id => sub(self.bodies[id].carried(add(now.at, scale(ray, hit.z)), t, t - share), before.at),
                };
                let (from, _) = before.place(was);
                // Inverted depth: 1 at the near plane, 0 at the far one.
                let d = if hit.z >= FAR { 0.0 } else { NEAR * (FAR - hit.z) / (hit.z * (FAR - NEAR)) };
                *out = [d, from[0] - at[0], from[1] - at[1]];
            }
        });
        Given { picture, bare, depth: both.iter().map(|v| v[0]).collect(), vectors: both.iter().map(|v| [v[1], v[2]]).collect() }
    }

    /// The picture that belongs at `t` between the two frames, with the interface of the newer.
    pub(super) fn truth(&self, size: [u32; 2], t: f32, samples: u32) -> Truth {
        let mut picture = self.picture(size, t, samples);
        self.interface(&mut picture, size);
        let (w, h) = (size[0] as f32, size[1] as f32);
        let views = [t, 0.0, 1.0].map(|t| View::new(&self.path, t, w / h));
        // The body in each pixel, and whether either frame does not show that place.
        let places: Vec<(usize, bool)> = rows(size, |y, row| {
            for (x, out) in row.iter_mut().enumerate() {
                let ray = views[0].ray([(x as f32 + 0.5) / w, (y as f32 + 0.5) / h]);
                let hit = self.hit(&views[0], t, ray);
                let shown = |k: usize, at: f32| {
                    let view = &views[k];
                    let d = match hit.id {
                        SKY => ray,
                        GROUND => sub(hit.at, view.at),
                        id => sub(self.bodies[id].carried(add(views[0].at, scale(ray, hit.z)), t, at), view.at),
                    };
                    let (p, z) = view.place(d);
                    if z <= 0.0 || !(0.0..1.0).contains(&p[0]) || !(0.0..1.0).contains(&p[1]) {
                        return false;
                    }
                    let there = self.hit(view, at, view.ray(p));
                    there.id == hit.id && (hit.id == SKY || (there.z - z).abs() < 0.02 * z + 0.02)
                };
                *out = (hit.id, !(shown(1, 0.0) && shown(2, 1.0)));
            }
        });
        let near = size[1] as i32 / 120;
        let edge = rows(size, |y, row: &mut [bool]| {
            for (x, out) in row.iter_mut().enumerate() {
                let own = places[y * size[0] as usize + x].0;
                *out = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)].iter().any(|(dx, dy)| {
                    (1..=near).any(|k| {
                        let (px, py) = (x as i32 + dx * k, y as i32 + dy * k);
                        (0..size[0] as i32).contains(&px)
                            && (0..size[1] as i32).contains(&py)
                            && places[(py * size[0] as i32 + px) as usize].0 != own
                    })
                });
            }
        });
        Truth { picture, edge, hole: places.iter().map(|p| p.1).collect() }
    }
}

fn body(shape: Shape, at: V3, moves: V3, paint: Paint) -> Body {
    Body { shape, at, moves, spin: 0.0, paint }
}

/// A street: houses on both sides, posts along the road, a few cars that stand.
fn street() -> Vec<Body> {
    let still = [0.0; 3];
    let tints = [[0.62, 0.50, 0.40], [0.55, 0.56, 0.60], [0.70, 0.62, 0.48], [0.46, 0.40, 0.38]];
    let mut all = Vec::new();
    for k in 0..5i32 {
        let z = 14.0 + 26.0 * k as f32;
        let (hl, hr) = (6.0 + 9.0 * hash(k, 1), 6.0 + 9.0 * hash(k, 2));
        all.push(body(Shape::Box([5.0, hl, 9.0]), [-19.0, hl, z], still, Paint::Wall(tints[k as usize % 4])));
        all.push(body(Shape::Box([5.0, hr, 9.0]), [19.0, hr, z + 9.0], still, Paint::Wall(tints[(k as usize + 2) % 4])));
    }
    for k in 0..5i32 {
        let z = 6.0 + 9.0 * k as f32;
        all.push(body(Shape::Box([0.06, 3.2, 0.06]), [-7.6, 3.2, z], still, Paint::Plain([0.16, 0.16, 0.17])));
        all.push(body(Shape::Box([0.06, 3.2, 0.06]), [7.6, 3.2, z + 4.0], still, Paint::Plain([0.18, 0.17, 0.16])));
    }
    all.push(body(Shape::Box([0.95, 0.7, 2.2]), [-5.2, 0.75, 17.0], still, Paint::Plain([0.75, 0.16, 0.12])));
    all.push(body(Shape::Box([0.95, 0.7, 2.2]), [5.4, 0.75, 26.0], still, Paint::Plain([0.80, 0.80, 0.82])));
    all
}

/// Someone standing at `at`: legs, body and head.
fn person(at: V3, moves: V3) -> [Body; 4] {
    let part = |shape, up: f32, side: f32, paint| body(shape, add(at, [side, up, 0.0]), moves, Paint::Plain(paint));
    [
        part(Shape::Ball([0.10, 0.48, 0.12]), 0.46, -0.12, [0.16, 0.20, 0.34]),
        part(Shape::Ball([0.10, 0.48, 0.12]), 0.46, 0.12, [0.15, 0.19, 0.32]),
        part(Shape::Ball([0.26, 0.40, 0.17]), 1.18, 0.0, [0.72, 0.28, 0.14]),
        part(Shape::Ball([0.12, 0.15, 0.13]), 1.70, 0.0, [0.66, 0.48, 0.38]),
    ]
}

/// The turn in radians that moves the middle of the picture by `share` of its height.
fn turn(share: f32) -> f32 {
    share * 2.0 * (FOV / 2.0).tan()
}

/// The scenes. The shares of the picture's height something moves by a frame: 0.07 to 0.14 of it are the 100 to 200
/// pixels of a fast turn at 1440 rows.
pub(super) fn all() -> Vec<Scene> {
    let eye = [0.0, 1.7, 0.0];
    let still = |yaw: [f32; 2]| Path { at: [eye, eye], yaw, pitch: -0.04 };
    let base = Scene {
        name: "",
        path: still([0.0, 0.0]),
        ground: Paint::Road,
        bodies: street(),
        shadows: Vec::new(),
        glass: None,
        rain: None,
        hud: false,
        dot: 0,
        light: 1.0,
        noise: 0.0,
        before: 1.0,
    };
    let with = |name, change: &dyn Fn(&mut Scene)| {
        let mut s = Scene { name, ..base.clone() };
        change(&mut s);
        s
    };
    let car = |at: V3, moves: V3, tint: V3| {
        [
            body(Shape::Box([2.2, 0.45, 0.95]), add(at, [0.0, 0.65, 0.0]), moves, Paint::Plain(tint)),
            body(Shape::Box([1.1, 0.32, 0.85]), add(at, [-0.1, 1.42, 0.0]), moves, Paint::Plain(scale(tint, 0.35))),
        ]
    };
    // The player's car from behind, and the camera with it.
    let own = |s: &mut Scene, ahead: f32| {
        s.path = Path { at: [[0.0, 2.6, -8.0], [0.0, 2.6, -8.0 + ahead]], yaw: [0.0, 0.0], pitch: -0.10 };
        let moves = [0.0, 0.0, ahead];
        s.bodies.push(body(Shape::Box([0.95, 0.42, 2.2]), [0.0, 0.62, 0.0], moves, Paint::Plain([0.10, 0.22, 0.52])));
        s.bodies.push(body(Shape::Box([0.80, 0.30, 1.1]), [0.0, 1.32, -0.1], moves, Paint::Plain([0.08, 0.09, 0.12])));
        s.shadows.push(Shadow { at: [0.35, -0.1], moves: [0.0, ahead], half: [1.35, 2.6], dark: 0.6 });
    };
    vec![
        with("still", &|_| {}),
        with("slow pan", &|s| s.path = still([0.0, turn(0.012)])),
        with("fast turn", &|s| s.path = still([-turn(0.035), turn(0.035)])),
        with("faster turn", &|s| s.path = still([-turn(0.07), turn(0.07)])),
        with("turn begins", &|s| {
            s.path = still([0.0, turn(0.07)]);
            s.bodies.extend(person([0.35, 0.0, 3.2], [0.0; 3]));
            s.before = 0.2;
        }),
        with("mover", &|s| {
            s.path = still([0.0, turn(0.02)]);
            s.bodies.extend(car([-1.4, 0.0, 9.0], [0.75, 0.0, 0.0], [0.82, 0.60, 0.10]));
        }),
        with("hole", &|s| {
            // Near and fast, over houses that move the other way.
            s.path = still([0.0, turn(0.025)]);
            s.bodies.extend(person([0.55, 0.0, 3.6], [-0.34, 0.0, 0.0]));
        }),
        with("posts", &|s| {
            s.path = Path { at: [eye, [0.30, 1.7, 0.0]], yaw: [0.0, turn(0.02)], pitch: -0.04 };
            for k in 0..9 {
                let at = [-3.2 + 0.8 * k as f32, 1.6, 5.0 + 1.1 * (k % 4) as f32];
                s.bodies.push(body(Shape::Box([0.022, 1.6, 0.022]), at, [0.0; 3], Paint::Plain([0.12, 0.12, 0.13])));
            }
            s.bodies.push(body(Shape::Box([4.0, 0.02, 0.02]), [0.0, 2.6, 6.0], [0.0; 3], Paint::Plain([0.10, 0.10, 0.10])));
        }),
        with("leaving", &|s| {
            s.path = still([0.0, turn(0.03)]);
            s.bodies.extend(car([-5.6, 0.0, 9.0], [-0.55, 0.0, 0.0], [0.15, 0.50, 0.30]));
            s.bodies.extend(person([2.55, 0.0, 4.2], [0.20, 0.0, 0.0]));
        }),
        with("driving", &|s| own(s, 0.7)),
        with("driving, turn", &|s| {
            own(s, 0.6);
            // The camera swings round the car: the car stays, the street goes by.
            let (a, d) = (turn(0.05), 8.0);
            let car = 0.6;
            s.path = Path {
                at: [[0.0, 2.6, -d], [-a.sin() * d, 2.6, car - a.cos() * d]],
                yaw: [0.0, a],
                pitch: -0.10,
            };
        }),
        with("on foot, turn", &|s| {
            s.bodies.extend(person([0.0, 0.0, 0.0], [0.0; 3]));
            let (a, d) = (turn(0.07), 3.0);
            let at = |yaw: f32| [0.45 * yaw.cos() - yaw.sin() * d, 1.75, -0.45 * yaw.sin() - yaw.cos() * d];
            s.path = Path { at: [at(-a / 2.0), at(a / 2.0)], yaw: [-a / 2.0, a / 2.0], pitch: -0.08 };
        }),
        with("glass", &|s| {
            s.path = still([0.0, turn(0.02)]);
            let pane = body(Shape::Box([0.55, 0.8, 0.01]), [-0.5, 1.6, 4.0], [0.16, 0.0, 0.0], Paint::Plain([0.10, 0.30, 0.32]));
            s.glass = Some((pane, 0.45));
        }),
        with("interface", &|s| {
            s.path = still([-turn(0.035), turn(0.035)]);
            s.hud = true;
        }),
        with("small dot", &|s| {
            s.path = still([-turn(0.035), turn(0.035)]);
            s.dot = 3;
        }),
        with("dot", &|s| {
            s.path = still([-turn(0.035), turn(0.035)]);
            s.dot = 6;
        }),
        with("from above", &|s| {
            // Steeply down on a street with traffic, turning.
            s.path = Path { at: [[0.0, 16.0, -6.0], [0.0, 16.0, -5.6]], yaw: [0.0, turn(0.03)], pitch: -0.85 };
            s.bodies.extend(car([-1.6, 0.0, 6.0], [0.9, 0.0, 0.0], [0.82, 0.60, 0.10]));
            s.bodies.extend(car([2.4, 0.0, 12.0], [-0.7, 0.0, 0.5], [0.15, 0.50, 0.30]));
            s.bodies.extend(person([0.5, 0.0, 9.0], [0.0, 0.0, 0.25]));
        }),
        with("night", &|s| {
            s.path = still([0.0, turn(0.04)]);
            s.bodies.extend(car([-1.4, 0.0, 9.0], [0.5, 0.0, 0.0], [0.82, 0.60, 0.10]));
            s.light = 0.035;
            s.noise = 5.0;
        }),
        with("fence", &|s| past_a_fence(s, 0.6)),
        with("fence and interface", &|s| {
            past_a_fence(s, 0.6);
            s.hud = true;
        }),
        with("wheels", &|s| {
            // A car beside, a little faster than the camera with it.
            s.path = Path { at: [[0.0, 1.2, 0.0], [0.55, 1.2, 0.0]], yaw: [0.0, 0.0], pitch: -0.06 };
            on_wheels(s, car, [-0.6, 0.0, 6.0]);
        }),
        with("wheels, crossing", &|s| {
            // The same car going by before a standing camera: its wheels move as far as they turn.
            s.path = Path { at: [[0.0, 1.2, 0.0]; 2], yaw: [0.0, 0.0], pitch: -0.06 };
            on_wheels(s, car, [-0.6, 0.0, 6.0]);
        }),
        with("wheels, aslant", &|s| {
            // From beside and before it: the wheels are narrower than high.
            s.path = Path { at: [[0.0, 1.2, 0.0], [0.60, 1.2, 0.0]], yaw: [-0.75, -0.75], pitch: -0.06 };
            on_wheels(s, car, [-5.0, 0.0, 5.0]);
        }),
        with("rain", &|s| {
            s.path = Path { at: [eye, [0.0, 1.7, 0.25]], yaw: [0.0, turn(0.02)], pitch: 0.0 };
            s.rain = Some(0.16);
        }),
        with("wires", &|s| {
            // Under the wires along and across a street, looking up at them.
            s.path = Path { at: [eye, [0.18, 1.7, 0.35]], yaw: [0.0, turn(0.03)], pitch: 0.22 };
            for k in 0..4 {
                let at = [-4.5 + 2.6 * k as f32, 7.0 + 0.35 * (k % 3) as f32, 40.0];
                s.bodies.push(body(Shape::Box([0.012, 0.012, 38.0]), at, [0.0; 3], Paint::Plain([0.05; 3])));
            }
            for k in 0..5 {
                let at = [0.0, 6.6 + 0.3 * (k % 2) as f32, 9.0 + 6.0 * k as f32];
                s.bodies.push(body(Shape::Box([9.0, 0.012, 0.012]), at, [0.0; 3], Paint::Plain([0.05; 3])));
            }
        }),
        with("mirror", &|s| {
            // From the driver's seat: the mirror and the dashboard go with the camera, the street goes by, and the
            // mirror shows the houses and the car behind.
            let moves = [0.0, 0.0, 0.7];
            s.path = Path { at: [[0.0, 1.3, 0.0], [0.0, 1.3, 0.7]], yaw: [0.0, 0.0], pitch: -0.02 };
            s.bodies.push(body(Shape::Box([0.17, 0.09, 0.01]), [0.38, 1.20, 0.75], moves, Paint::Plain([0.06; 3])));
            s.bodies.push(body(Shape::Box([0.15, 0.075, 0.01]), [0.38, 1.20, 0.735], moves, Paint::Mirror));
            s.bodies.push(body(Shape::Box([1.2, 0.12, 0.25]), [0.0, 0.85, 0.85], moves, Paint::Plain([0.10, 0.09, 0.09])));
            s.bodies.push(body(Shape::Box([5.0, 9.0, 14.0]), [19.0, 9.0, -17.0], [0.0; 3], Paint::Wall([0.62, 0.50, 0.40])));
            s.bodies.push(body(Shape::Box([0.95, 0.7, 2.2]), [5.4, 0.75, -11.0], [0.0, 0.0, 0.9], Paint::Plain([0.80, 0.70, 0.12])));
        }),
    ]
}

/// A car at `at` going 0.62 meters a frame along x, on wheels that turn with it.
fn on_wheels(s: &mut Scene, car: impl Fn(V3, V3, V3) -> [Body; 2], at: V3) {
    let moves = [0.62, 0.0, 0.0];
    s.bodies.extend(car(at, moves, [0.70, 0.12, 0.10]));
    for side in [-1.4, 1.4] {
        let wheel = body(Shape::Ball([0.34, 0.34, 0.12]), add(at, [side, 0.34, -0.95]), moves, Paint::Spokes);
        s.bodies.push(Body { spin: -moves[0] / 0.34, ..wheel });
    }
    s.shadows.push(Shadow { at: [at[0], at[2]], moves: [moves[0], 0.0], half: [2.4, 1.2], dark: 0.55 });
}

/// The view out of a car's side window: a fence of boards 5 m away, houses and trees behind it, `by` meters a frame.
fn past_a_fence(s: &mut Scene, by: f32) {
    let side = std::f32::consts::FRAC_PI_2;
    s.path = Path { at: [[0.0, 1.5, 20.0], [0.0, 1.5, 20.0 + by]], yaw: [side, side], pitch: 0.0 };
    let fence = Shape::Fence { long: 60.0, high: 0.8, every: 0.42, wide: 0.16 };
    s.bodies.push(body(fence, [5.0, 0.8, 20.0], [0.0; 3], Paint::Plain([0.50, 0.36, 0.22])));
    for k in 0..6i32 {
        let at = [10.0 + 2.0 * hash(k, 3), 1.7, 8.0 + 4.5 * k as f32];
        s.bodies.push(body(Shape::Ball([1.3, 1.5, 1.3]), add(at, [0.0, 1.6, 0.0]), [0.0; 3], Paint::Plain([0.12, 0.30, 0.10])));
        s.bodies.push(body(Shape::Box([0.12, 1.2, 0.12]), sub(at, [0.0, 0.5, 0.0]), [0.0; 3], Paint::Plain([0.20, 0.14, 0.09])));
    }
}
