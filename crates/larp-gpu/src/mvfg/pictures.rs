//! The generated pictures against the true ones: [`super::scenes`] draws the two frames a generation is given and the
//! picture that belongs between them, the generator runs on a D3D12 device of the test's own (a card, or Windows'
//! software one), and what it wrote is read back and compared. Skipped where there is no device or no `D3DCompile`
//! that takes the shader (Wine's).
//!
//! [`every_generated_picture_is_one_of_its_own_time_and_near_the_true_one`] holds a few small scenes to what they
//! measured when it was written.
//!
//! `cargo test -p larp-gpu --lib -- --ignored --nocapture the_table_of_generated_pictures` prints the whole table.
//! `MVFG_SHADER` names other shader files to measure in its place, separated by `;`, `MVFG_SCENES` the scenes (parts
//! of their names, by `;`), `MVFG_ROWS` the pictures' rows (720), and `MVFG_PICTURES` a folder to write pictures to.

use super::scenes::{FAR, Given, NEAR, Scene, Truth};
use super::*;
use windows::Win32::System::Threading::INFINITE;

type Picture = Vec<[f32; 3]>;

/// A device of the test's own with a queue, a list and the generator's passes.
struct Card {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
}

fn device() -> Option<ID3D12Device> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
    let mut made: Option<ID3D12Device> = None;
    // SAFETY: plain device creation with live out-pointers, on the default adapter, else on WARP's.
    unsafe {
        if D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut made).is_ok() && made.is_some() {
            return made;
        }
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().ok()?;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut made).ok()?;
    }
    made
}

impl Card {
    /// None, said why, where the test cannot run.
    fn new() -> Option<Card> {
        let Some(device) = device() else {
            eprintln!("skipped: no D3D12 device, not even WARP");
            return None;
        };
        Some(Card::on(device))
    }

    fn on(device: ID3D12Device) -> Card {
        // SAFETY: plain object creation on a live device.
        unsafe {
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).expect("a queue");
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
            list.Close().expect("an empty list closes");
            Card { device, queue, fence, allocator, list }
        }
    }

    /// The generator's passes of `shader` on this device; none, said why, where no compiler takes it.
    fn passes(&self, shader: &str) -> Option<&'static Shared> {
        match Shared::new(&self.device, shader) {
            Ok(shared) => Some(Box::leak(Box::new(shared))),
            Err(why) if crate::host::on_wine() && why.contains("0x80004001") => {
                eprintln!("skipped: this D3DCompile does not take the shader ({why})");
                None
            }
            Err(why) => panic!("{why}"),
        }
    }

    /// Runs what `record` records and waits for it; how long the card took, in ms.
    fn run(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> f64 {
        static VALUE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let value = VALUE.fetch_add(1, Relaxed) + 1;
        // SAFETY: the list's last run was waited for; an open list, closed before it runs.
        unsafe {
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, None).unwrap();
            record(&self.list);
            self.list.Close().unwrap();
            let started = std::time::Instant::now();
            self.queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&self.list).unwrap())]);
            self.queue.Signal(&self.fence, value).unwrap();
            let done = windows::Win32::System::Threading::CreateEventW(None, false, false, None).unwrap();
            self.fence.SetEventOnCompletion(value, done).unwrap();
            windows::Win32::System::Threading::WaitForSingleObject(done, INFINITE);
            let _ = windows::Win32::Foundation::CloseHandle(done);
            self.device.GetDeviceRemovedReason().expect("the device is there after the list");
            started.elapsed().as_secs_f64() * 1e3
        }
    }

    fn buffer(&self, bytes: u64, kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
        made.unwrap()
    }

    /// A texture of `size` and `format` with `data` (four bytes a pixel), as the generator reads its inputs.
    fn texture(&self, size: [u32; 2], format: DXGI_FORMAT, data: &[[u8; 4]]) -> ID3D12Resource {
        let made = make_resource(
            &self.device,
            &texture_desc(size, format, D3D12_RESOURCE_FLAG_NONE),
            D3D12_RESOURCE_STATE_COPY_DEST,
            "an input",
        )
        .unwrap();
        let (layout, pitch, bytes) = self.layout(size, format);
        let from = self.buffer(bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        let mut mapped = std::ptr::null_mut();
        // SAFETY: a mapped upload buffer of `bytes`, written row by row inside it; the copy is waited for.
        unsafe {
            from.Map(0, None, Some(&mut mapped)).unwrap();
            for (y, row) in data.chunks(size[0] as usize).enumerate() {
                std::ptr::copy_nonoverlapping(row.as_ptr().cast::<u8>(), mapped.cast::<u8>().add(y * pitch), row.len() * 4);
            }
            from.Unmap(0, None);
            self.run(|list| {
                list.CopyTextureRegion(&whole(&made), 0, 0, 0, &placed(&from, layout), None);
                list.ResourceBarrier(&[transition(&made, D3D12_RESOURCE_STATE_COPY_DEST, HISTORY_REST)]);
            });
        }
        made
    }

    fn layout(&self, size: [u32; 2], format: DXGI_FORMAT) -> (D3D12_PLACED_SUBRESOURCE_FOOTPRINT, usize, u64) {
        let (mut layout, mut bytes) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
        let desc = texture_desc(size, format, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: a live device and out-pointers.
        unsafe { self.device.GetCopyableFootprints(&desc, 0, 1, 0, Some(&mut layout), None, None, Some(&mut bytes)) };
        (layout, layout.Footprint.RowPitch as usize, bytes)
    }

    /// The picture in `texture` (the state of unordered access, left as it was).
    fn read(&self, texture: &ID3D12Resource, size: [u32; 2]) -> Picture {
        self.read_at_rest(texture, size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)
    }

    /// The picture in `texture`, which rests in the state `rest`.
    fn read_at_rest(&self, texture: &ID3D12Resource, size: [u32; 2], rest: D3D12_RESOURCE_STATES) -> Picture {
        let (layout, pitch, bytes) = self.layout(size, FORMAT);
        let to = self.buffer(bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        // SAFETY: the copy is waited for before the readback buffer is mapped and read inside its size.
        unsafe {
            self.run(|list| {
                let copy = D3D12_RESOURCE_STATE_COPY_SOURCE;
                list.ResourceBarrier(&[transition(texture, rest, copy)]);
                list.CopyTextureRegion(&placed(&to, layout), 0, 0, 0, &whole(texture), None);
                list.ResourceBarrier(&[transition(texture, copy, rest)]);
            });
            let mut mapped = std::ptr::null_mut();
            to.Map(0, None, Some(&mut mapped)).unwrap();
            let all = std::slice::from_raw_parts(mapped.cast::<u8>(), bytes as usize);
            let made = (0..size[1] as usize)
                .flat_map(|y| all[y * pitch..][..size[0] as usize * 4].chunks(4).map(|p| [0, 1, 2].map(|i| f32::from(p[i]))))
                .collect();
            to.Unmap(0, None);
            made
        }
    }
}

fn whole(texture: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer; the location never releases it.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    }
}

fn placed(buffer: &ID3D12Resource, layout: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: as in `whole`.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: layout },
    }
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

/// `v` as a 16-bit float (rounded; the values here are far from its limits).
fn half(v: f32) -> u16 {
    let (sign, bits) = (((v.to_bits() >> 16) & 0x8000) as u16, v.abs().to_bits());
    if bits < 0x3880_0000 {
        // Under the least normal: steps of 2^-24.
        return sign | (v.abs() * 16_777_216.0).round() as u16;
    }
    sign | ((bits - 0x3800_0000 + 0x1000) >> 13).min(0x7BFF) as u16
}

/// One frame's textures.
struct Inputs {
    picture: ID3D12Resource,
    bare: ID3D12Resource,
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
}

impl Inputs {
    fn new(card: &Card, given: &Given, size: [u32; 2], render: [u32; 2]) -> Inputs {
        let bytes = |p: &Picture| -> Vec<[u8; 4]> {
            p.iter().map(|c| [c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, 255]).collect()
        };
        let depth: Vec<[u8; 4]> = given.depth.iter().map(|d| d.to_le_bytes()).collect();
        let vectors: Vec<[u8; 4]> = given
            .vectors
            .iter()
            .map(|v| {
                let (x, y) = (half(v[0]).to_le_bytes(), half(v[1]).to_le_bytes());
                [x[0], x[1], y[0], y[1]]
            })
            .collect();
        Inputs {
            picture: card.texture(size, FORMAT, &bytes(&given.picture)),
            bare: card.texture(size, FORMAT, &bytes(&given.bare)),
            depth: card.texture(render, DXGI_FORMAT_R32_FLOAT, &depth),
            vectors: card.texture(render, DXGI_FORMAT_R16G16_FLOAT, &vectors),
        }
    }
}

/// How the generator is run: with the title's picture, or the one without its interface, which is then put back.
#[derive(Clone, Copy, PartialEq)]
enum Interface {
    InPicture,
    PutBack,
}

/// Two frames of a scene on a device given, for the test of whole presents (`crate::dlssfg`).
pub(crate) struct TwoFrames {
    card: Card,
    frames: [Inputs; 2],
    pub(crate) size: [u32; 2],
    pub(crate) render: [u32; 2],
}

/// One of [`TwoFrames`], as the title gives it: the picture in the common state, the others as a shader reads them.
pub(crate) struct OneFrame<'a> {
    pub(crate) picture: &'a ID3D12Resource,
    pub(crate) depth: &'a ID3D12Resource,
    pub(crate) vectors: &'a ID3D12Resource,
    pub(crate) jitter: [f32; 2],
}

impl TwoFrames {
    pub(crate) const FORMAT: DXGI_FORMAT = FORMAT;
    /// What the title's dispatch names: its planes, inverted.
    pub(crate) const PLANES: [f32; 2] = [FAR, NEAR];

    pub(crate) fn on(device: &ID3D12Device, rows: u32) -> TwoFrames {
        let card = Card::on(device.clone());
        let (size, render) = sizes(rows);
        let scene = super::scenes::all().into_iter().find(|s| s.name == "mover").expect("the scene");
        let frames = [0, 1].map(|i| Inputs::new(&card, &scene.given(size, render, i as f32, JITTER[i], 1), size, render));
        card.run(|list| {
            // SAFETY: an open list; the pictures as [`Card::texture`] left them.
            unsafe { list.ResourceBarrier(&[0, 1].map(|i| transition(&frames[i].picture, HISTORY_REST, D3D12_RESOURCE_STATE_COMMON))) };
        });
        TwoFrames { card, frames, size, render }
    }

    pub(crate) fn frame(&self, i: usize) -> OneFrame<'_> {
        let Inputs { picture, depth, vectors, .. } = &self.frames[i];
        OneFrame { picture, depth, vectors, jitter: JITTER[i] }
    }

    /// The picture in `texture`, of these frames' size, which rests in the state `rest`.
    pub(crate) fn read(&self, texture: &ID3D12Resource, rest: D3D12_RESOURCE_STATES) -> Vec<[f32; 3]> {
        self.card.read_at_rest(texture, self.size, rest)
    }
}

struct Generator<'a> {
    card: &'a Card,
    context: Context,
    size: [u32; 2],
    render: [u32; 2],
    outputs: Vec<ID3D12Resource>,
}

impl<'a> Generator<'a> {
    fn new(card: &'a Card, shared: &'static Shared, size: [u32; 2], render: [u32; 2]) -> Self {
        let context = Context::make_on(&card.device, shared, size, FORMAT, render).unwrap();
        let desc = texture_desc(size, FORMAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let outputs = (0..MOST)
            .map(|_| make_resource(&card.device, &desc, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "an output").unwrap())
            .collect();
        Generator { card, context, size, render, outputs }
    }

    /// One frame of the title's, `each` generated to it; the card's time in ms, and whether it generated.
    fn frame(
        &self,
        given: &Inputs,
        (jitter, camera): ([f32; 2], Option<Between>),
        each: usize,
        reset: bool,
        how: Interface,
    ) -> (f64, bool) {
        let bare = how == Interface::PutBack;
        let outputs = &self.outputs[..each];
        let mut made = false;
        let ms = self.card.run(|list| {
            let frame = Frame {
                depth: &given.depth,
                vectors: &given.vectors,
                picture: if bare { &given.bare } else { &given.picture },
                outputs,
                size: self.size,
                format: FORMAT,
                render: self.render,
                vectors_scale: [self.render[0] as f32, self.render[1] as f32],
                jitter,
                camera,
                planes: [FAR, NEAR],
                depth_inverted: true,
                reset,
                bare,
            };
            made = self.context.generate(list, &frame).unwrap();
            if bare && made {
                let shared = self.context.shared;
                interface_on(&self.card.device, shared, list, &given.picture, &given.bare, outputs, self.size, FORMAT)
                    .unwrap();
            }
        });
        (ms, made)
    }

    fn pictures(&self, each: usize) -> Vec<Picture> {
        self.outputs[..each].iter().map(|o| self.card.read(o, self.size)).collect()
    }
}

/// The mean of `off(k)` over the pixels `of` marks (all: none given); none marked: NaN.
fn mean(count: usize, of: Option<&[bool]>, off: impl Fn(usize) -> f32) -> f32 {
    let (mut sum, mut n) = (0.0f64, 0u32);
    for k in (0..count).filter(|&k| of.is_none_or(|of| of[k])) {
        sum += f64::from(off(k));
        n += 1;
    }
    (sum / f64::from(n)) as f32
}

fn squares(a: &Picture, b: &Picture, of: Option<&[bool]>) -> f32 {
    mean(a.len(), of, |k| [0, 1, 2].iter().map(|&i| (a[k][i] - b[k][i]).powi(2)).sum::<f32>() / 3.0)
}

/// The peak signal to noise ratio in dB, 99 at most (no difference).
fn psnr(a: &Picture, b: &Picture, of: Option<&[bool]>) -> f32 {
    let e = squares(a, b, of);
    if e.is_nan() { e } else { (10.0 * (255.0f32 * 255.0 / e.max(1e-9)).log10()).min(99.0) }
}

fn absolute(a: &Picture, b: &Picture) -> f32 {
    mean(a.len(), None, |k| [0, 1, 2].iter().map(|&i| (a[k][i] - b[k][i]).abs()).sum::<f32>() / 3.0)
}

/// The mean difference in the worst of 200 blocks of 8 by 8 pixels: what the eye finds first.
fn worst_blocks(a: &Picture, b: &Picture, size: [u32; 2]) -> f32 {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut all: Vec<f32> = (0..(h / 8) * (w / 8))
        .map(|n| {
            let (x0, y0) = (n % (w / 8) * 8, n / (w / 8) * 8);
            mean(64, None, |k| {
                let k = (y0 + k / 8) * w + x0 + k % 8;
                [0, 1, 2].iter().map(|&i| (a[k][i] - b[k][i]).abs()).sum::<f32>() / 3.0
            })
        })
        .collect();
    all.sort_unstable_by(f32::total_cmp);
    all[(all.len() - 1) * 199 / 200]
}

/// The time at which the true picture is nearest to `made`: the lowest point of the curve through its distances from
/// the true ones a little before `t`, at it and a little after.
fn landed(made: &Picture, around: &[Picture; 2], at: &Picture, t: f32, off: f32) -> f32 {
    let [before, after] = [0, 1].map(|i| squares(made, &around[i], None));
    let here = squares(made, at, None);
    let curve = before - 2.0 * here + after;
    if curve <= 1e-6 { f32::NAN } else { t + off * 0.5 * (before - after) / curve }
}

fn ppm(folder: &std::path::Path, name: &str, picture: &Picture, size: [u32; 2]) {
    let mut out = format!("P6\n{} {}\n255\n", size[0], size[1]).into_bytes();
    out.extend(picture.iter().flatten().map(|v| v.round() as u8));
    std::fs::write(folder.join(name.replace([' ', ','], "-") + ".ppm"), out).unwrap();
}

/// The jitter of the two frames, in render pixels.
const JITTER: [[f32; 2]; 2] = [[0.31, -0.42], [-0.44, 0.27]];

/// A scene drawn: its two frames, and the true pictures by their time in sixtieths of the step from A to B.
struct Drawn {
    scene: Scene,
    how: Interface,
    given: [Given; 2],
    truth: std::collections::BTreeMap<u32, Truth>,
    around: std::collections::BTreeMap<u32, [Picture; 2]>,
    /// How far `around` is from its time.
    off: f32,
}

/// `k` of `of` steps in sixtieths (2 to 6 all divide it).
fn sixtieth(k: usize, of: usize) -> u32 {
    (k * 60 / of) as u32
}

fn sizes(rows: u32) -> ([u32; 2], [u32; 2]) {
    let size = [rows * 16 / 9, rows];
    (size, size.map(|s| s * 2 / 3))
}

impl Drawn {
    fn new(scene: &Scene, how: Interface, rows: u32, each: &[usize], samples: u32) -> Drawn {
        let (size, render) = sizes(rows);
        let given = [0, 1].map(|i| scene.given(size, render, i as f32, JITTER[i], samples));
        let speed = given[1].vectors.iter().map(|v| (v[0] * size[0] as f32).hypot(v[1] * size[1] as f32)).fold(0.0, f32::max);
        let off = (3.0 / speed.max(1e-3)).clamp(0.005, 0.08);
        let (mut truth, mut around) = (std::collections::BTreeMap::new(), std::collections::BTreeMap::new());
        for &n in each {
            for k in 1..=n {
                let at = sixtieth(k, n + 1);
                truth.entry(at).or_insert_with(|| scene.truth(size, at as f32 / 60.0, samples));
                around.entry(at).or_insert_with(|| {
                    [-off, off].map(|o| {
                        let mut p = scene.picture(size, at as f32 / 60.0 + o, samples);
                        scene.interface(&mut p, size);
                        p
                    })
                });
            }
        }
        Drawn { scene: scene.clone(), how, given, truth, around, off }
    }

    fn name(&self) -> String {
        match self.how {
            Interface::InPicture => self.scene.name.to_owned(),
            Interface::PutBack => format!("{}, put back", self.scene.name),
        }
    }
}

/// What one multiplier's generated pictures of one scene measured.
struct Measured {
    whole: Vec<f32>,
    edge: Vec<f32>,
    hole: Vec<f32>,
    blocks: Vec<f32>,
    /// How far from its own time each landed, as a share of the step between two shown pictures.
    late: Vec<f32>,
    /// The least difference between two shown pictures that follow each other, as a share of the true ones'.
    moved: f32,
    /// How far the 12 by 12 pixels at the middle are from the true ones, of 255: a sight's dot.
    middle: Vec<f32>,
    ms: f64,
    made: Vec<Picture>,
}

/// The mean difference in the 12 by 12 pixels at the middle of the picture.
fn middle(a: &Picture, b: &Picture, size: [u32; 2]) -> f32 {
    let (w, x0, y0) = (size[0] as usize, size[0] as usize / 2 - 6, size[1] as usize / 2 - 6);
    mean(144, None, |k| {
        let k = (y0 + k / 12) * w + x0 + k % 12;
        [0, 1, 2].iter().map(|&i| (a[k][i] - b[k][i]).abs()).sum::<f32>() / 3.0
    })
}

/// Generates between the scene's two frames and measures it. `cut`: the first of them is right behind a cut, where the
/// camera's move to it is not known, as the layer gives it; else it stands for one in the middle of a run.
fn measure(generator: &Generator, drawn: &Drawn, inputs: &[Inputs; 2], each: usize, cut: bool) -> Measured {
    let camera = |i: usize| (!cut || i == 1).then(|| drawn.scene.between(generator.size, i as f32));
    let moved = [0, 1].map(|i| (JITTER[i], camera(i)));
    let (_, made) = generator.frame(&inputs[0], moved[0], each, true, drawn.how);
    assert!(!made, "nothing is generated to the first frame");
    let (ms, made) = generator.frame(&inputs[1], moved[1], each, false, drawn.how);
    assert!(made);
    let made = generator.pictures(each);
    let of = each + 1;
    let mut m = Measured {
        whole: Vec::new(),
        edge: Vec::new(),
        hole: Vec::new(),
        blocks: Vec::new(),
        late: Vec::new(),
        moved: f32::INFINITY,
        middle: Vec::new(),
        ms,
        made: Vec::new(),
    };
    for (k, picture) in made.iter().enumerate() {
        let at = sixtieth(k + 1, of);
        let truth = &drawn.truth[&at];
        m.whole.push(psnr(picture, &truth.picture, None));
        m.edge.push(psnr(picture, &truth.picture, Some(&truth.edge)));
        m.hole.push(psnr(picture, &truth.picture, Some(&truth.hole)));
        m.blocks.push(worst_blocks(picture, &truth.picture, generator.size));
        m.middle.push(middle(picture, &truth.picture, generator.size));
        let t = at as f32 / 60.0;
        m.late.push((landed(picture, &drawn.around[&at], &truth.picture, t, drawn.off) - t) * of as f32);
    }
    let true_at = |k: usize| match k {
        0 => &drawn.given[0].picture,
        k if k == of => &drawn.given[1].picture,
        k => &drawn.truth[&sixtieth(k, of)].picture,
    };
    let shown_at = |k: usize| if k == 0 || k == of { true_at(k) } else { &made[k - 1] };
    for k in 0..of {
        let should = absolute(true_at(k), true_at(k + 1));
        if should > 0.05 {
            m.moved = m.moved.min(absolute(shown_at(k), shown_at(k + 1)) / should);
        }
    }
    m.made = made;
    m
}

fn average(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len() as f32
}
fn least(v: &[f32]) -> f32 {
    v.iter().copied().fold(f32::INFINITY, f32::min)
}
fn most(v: &[f32]) -> f32 {
    v.iter().copied().fold(0.0, |a, b| a.max(b.abs()))
}

/// Every scene, the one with an interface also as it is generated where the picture without it is known.
fn scenes(named: &str) -> Vec<(Scene, Interface)> {
    let parts: Vec<&str> = named.split(';').map(str::trim).filter(|p| !p.is_empty()).collect();
    super::scenes::all()
        .into_iter()
        .filter(|s| parts.is_empty() || parts.iter().any(|p| p.strip_prefix('=').map_or(s.name.contains(p), |p| s.name == p)))
        .flat_map(|s| {
            let both = s.hud;
            std::iter::once((s.clone(), Interface::InPicture)).chain(both.then_some((s, Interface::PutBack)))
        })
        .collect()
}

/// At every multiplier: each generated picture is near the true one (dB, per scene, a little under what it measured),
/// nearer than either real frame or a blend of the two by far, lands at its own time, and moves on from the picture
/// shown before it as far as the true one does.
#[test]
fn every_generated_picture_is_one_of_its_own_time_and_near_the_true_one() {
    const ROWS: u32 = 144;
    let Some(card) = Card::new() else { return };
    let Some(shared) = card.passes(SOURCE) else { return };
    let (size, render) = sizes(ROWS);
    let generator = Generator::new(&card, shared, size, render);
    let all = 1..=MOST as usize;
    for (name, how, floor, multipliers) in [
        ("driving, turn", Interface::InPicture, 35.4, all),
        ("interface", Interface::PutBack, 35.0, 3..=3),
        ("small dot", Interface::InPicture, 33.5, 2..=2),
        // (35.3 while the wall past the picture's edge and what stands still were guessed from one place alone.)
        ("on foot, turn", Interface::InPicture, 36.0, 2..=2),
        // (29.3 while the houses behind the fence were taken for what is before it.)
        ("fence", Interface::InPicture, 29.8, 1..=1),
        // (29.4 at the first while houses behind it were taken for what stands still on the screen.)
        ("fence", Interface::InPicture, 29.7, 3..=3),
        // (27.4, 28.1 and 31.6 while a wheel went along the chords of its turn, and shrank half way; 33.2, 35.6 and 32.4
        // while its outline turned with it.)
        ("wheels", Interface::InPicture, 34.3, 1..=1),
        ("wheels, crossing", Interface::InPicture, 36.2, 1..=1),
        ("wheels, aslant", Interface::InPicture, 33.0, 1..=1),
        // (32.5 behind a cut while the camera was taken to have turned before it as it did since.)
        ("turn begins", Interface::InPicture, 35.0, 1..=1),
    ] {
        let scene = super::scenes::all().into_iter().find(|s| s.name == name).expect(name);
        let drawn = Drawn::new(&scene, how, ROWS, &multipliers.clone().collect::<Vec<_>>(), 2);
        let inputs = [0, 1].map(|i| Inputs::new(&card, &drawn.given[i], size, render));
        for (each, cut) in multipliers.flat_map(|each| [(each, false), (each, true)]) {
            let m = measure(&generator, &drawn, &inputs, each, cut);
            let what = format!("{name} at {}x{}", each + 1, if cut { ", behind a cut" } else { "" });
            println!("{what}: {:.2?} dB, late {:.2?}, moved {:.2}, middle {:.2?}", m.whole, m.late, m.moved, m.middle);
            // The road beside a wheel, that one frame shows. (31.1 and 29.3 while the wheel's edge was taken from what is
            // beside another part of it: a red wall's.)
            let beside = [("wheels", 31.3), ("wheels, crossing", 30.4)].into_iter().find(|b| b.0 == name).map_or(0.0, |b| b.1);
            assert!(beside == 0.0 || least(&m.hole) > beside, "{what}: what one frame shows: {:?} dB", m.hole);
            // (Shared by four groups of the pass that finds what stands still, the dot was off by 4.9.)
            assert!(name != "small dot" || most(&m.middle) < 3.0, "{what}: the dot at the middle: {:?}", m.middle);
            for (k, &made) in m.whole.iter().enumerate() {
                let at = sixtieth(k + 1, each + 1);
                let (truth, t) = (&drawn.truth[&at].picture, at as f32 / 60.0);
                let [a, b] = [0, 1].map(|i| &drawn.given[i].picture);
                let blend: Picture = a.iter().zip(b).map(|(a, b)| [0, 1, 2].map(|i| a[i] * (1.0 - t) + b[i] * t)).collect();
                let without = psnr(a, truth, None).max(psnr(b, truth, None)).max(psnr(&blend, truth, None));
                assert!(made > floor, "{what}, picture {}: {made} dB", k + 1);
                assert!(made > without + 5.0, "{what}, picture {}: {made} dB, a copy or a blend {without}", k + 1);
            }
            assert!(most(&m.late) < 0.1, "{what}: shown steps from their times: {:?}", m.late);
            assert!(m.moved > 0.85, "{what}: two shown pictures are {} as far apart as the true ones", m.moved);
        }
    }
}

/// The interface in the picture stays where it is over what only one of the two frames shows as well: a map while a fence
/// goes by behind it. (Its own pixels were at 21.2 dB while nothing was taken for standing still there.)
#[test]
fn a_map_stays_where_it_is_over_what_one_frame_alone_shows() {
    const ROWS: u32 = 144;
    let Some(card) = Card::new() else { return };
    let Some(shared) = card.passes(SOURCE) else { return };
    let (size, render) = sizes(ROWS);
    let generator = Generator::new(&card, shared, size, render);
    let scene = super::scenes::all().into_iter().find(|s| s.name == "fence and interface").expect("the scene");
    let drawn = Drawn::new(&scene, Interface::InPicture, ROWS, &[2], 2);
    let inputs = [0, 1].map(|i| Inputs::new(&card, &drawn.given[i], size, render));
    let m = measure(&generator, &drawn, &inputs, 2, false);
    // Its own: hardly anything of what is behind them comes through.
    let over = [0.0, 255.0].map(|v| {
        let mut p: Picture = vec![[v; 3]; (size[0] * size[1]) as usize];
        scene.interface(&mut p, size);
        p
    });
    let own: Vec<bool> = over[0].iter().zip(&over[1]).map(|(black, white)| white[0] - black[0] < 40.0).collect();
    for (k, picture) in m.made.iter().enumerate() {
        let near = psnr(picture, &drawn.truth[&sixtieth(k + 1, 3)].picture, Some(&own));
        println!("picture {}: the interface's own pixels {near:.2} dB", k + 1);
        assert!(near > 21.35, "picture {}: the interface's own pixels {near} dB", k + 1);
    }
}

/// The passes made without the rules' switches generate the very pictures of the ones that have them, all rules on.
#[test]
fn the_switches_nobody_set_change_nothing() {
    const ROWS: u32 = 144;
    let Some(card) = Card::new() else { return };
    let with = format!("#undef ALL_RULES\n{SOURCE}");
    let (Some(without), Some(with)) = (card.passes(SOURCE), card.passes(&with)) else { return };
    let (size, render) = sizes(ROWS);
    for name in ["driving, turn", "fence and interface", "wheels"] {
        let scene = super::scenes::all().into_iter().find(|s| s.name == name).expect("the scene");
        let given = [0, 1].map(|i| Inputs::new(&card, &scene.given(size, render, i as f32, JITTER[i], 1), size, render));
        let moved = [0, 1].map(|i| scene.between(size, i as f32));
        let made = [without, with].map(|passes| {
            let generator = Generator::new(&card, passes, size, render);
            for i in [0, 1] {
                generator.frame(&given[i], (JITTER[i], Some(moved[i])), 2, false, Interface::InPicture);
            }
            generator.pictures(2)
        });
        assert!(made[0] == made[1], "{name}");
    }
}

/// After a cut there is no frame to generate from: nothing is, the pictures' textures keep what they had, and the
/// generation says so. The frame after it is generated to as ever.
#[test]
fn a_cut_generates_nothing_and_says_so() {
    const ROWS: u32 = 90;
    let Some(card) = Card::new() else { return };
    let Some(shared) = card.passes(SOURCE) else { return };
    let (size, render) = sizes(ROWS);
    let generator = Generator::new(&card, shared, size, render);
    let scene = super::scenes::all().into_iter().find(|s| s.hud).expect("a scene with an interface");
    let given = [0, 1].map(|i| Inputs::new(&card, &scene.given(size, render, i as f32, JITTER[i], 1), size, render));
    let moved = [0, 1].map(|i| (JITTER[i], scene.between(size, i as f32)));
    let frame = |i: usize, reset: bool, how| generator.frame(&given[i], (moved[i].0, (!reset).then_some(moved[i].1)), 2, reset, how).1;
    assert!(!frame(0, false, Interface::InPicture), "the first frame has none before it");
    assert!(frame(1, false, Interface::InPicture));
    let before = generator.pictures(2);
    assert!(absolute(&before[0], &before[1]) > 0.05, "two pictures, not one twice");
    assert!(!frame(0, true, Interface::InPicture), "a cut");
    assert!(generator.pictures(2) == before, "the textures are left as they were");
    assert!(frame(1, false, Interface::InPicture), "the frame after the cut");
    let near = psnr(&generator.pictures(2)[0], &before[0], None);
    assert!(near > 40.0, "from the same two frames, about the same pictures, though less is known: {near} dB");
    assert!(!frame(0, false, Interface::PutBack), "with the interface, then without it: the two are not mixed");
    assert!(frame(1, false, Interface::PutBack));
}

/// The passes made ahead on their thread are there when the first use comes, one right away waits for them and makes
/// none itself, and they draw what passes made in place do.
#[test]
fn the_first_use_finds_the_passes_made_ahead() {
    type Passes = MadeOnce<Result<Shared, String>>;
    const ROWS: u32 = 90;
    let Some(card) = Card::new() else { return };
    let Some(in_place) = card.passes(SOURCE) else { return };
    let fresh = || -> &'static Passes { Box::leak(Box::new(MadeOnce::new())) };
    let ahead = |once: &'static Passes| {
        let device = card.device.clone();
        once.ahead(move || Shared::new(&device, SOURCE));
    };
    let first_use = |once: &'static Passes, may_make: bool| {
        let (made, waited) = once.get(|| {
            assert!(may_make, "compiled a second time");
            Shared::new(&card.device, SOURCE)
        });
        (made.as_ref().expect("the passes"), waited.expect("the first use"))
    };
    let (_, alone) = first_use(fresh(), true);
    let early = fresh();
    ahead(early);
    while early.made.get().is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let (_, after) = first_use(early, false);
    let late = fresh();
    ahead(late);
    // (Let the thread begin: without that this one may, which is as well, but is not what is looked at.)
    std::thread::sleep(alone / 10);
    let (made, right_away) = first_use(late, false);
    println!(
        "the first use waits {alone:.1?} with nothing made ahead, {after:.1?} after the thread, {right_away:.1?} soon \
         after its start"
    );
    assert!(after * 4 < alone, "made ahead, the first use still waits {after:?} (nothing made ahead: {alone:?})");

    let (size, render) = sizes(ROWS);
    let scene = super::scenes::all().into_iter().find(|s| s.name == "driving, turn").expect("the scene");
    let drawn = Drawn::new(&scene, Interface::InPicture, ROWS, &[1], 1);
    let inputs = [0, 1].map(|i| Inputs::new(&card, &drawn.given[i], size, render));
    let draws = |shared| measure(&Generator::new(&card, shared, size, render), &drawn, &inputs, 1, false).made;
    assert!(draws(made) == draws(in_place), "passes made on the thread draw another picture");
}

#[test]
#[ignore = "minutes of work; prints a table (module comment)"]
fn the_table_of_generated_pictures() {
    let named = |name: &str| std::env::var(name).unwrap_or_default();
    let Some(card) = Card::new() else { return };
    let mut shaders: Vec<(String, String)> = named("MVFG_SHADER")
        .split(';')
        .filter(|f| !f.is_empty())
        .map(|f| (f.rsplit(['/', '\\']).next().unwrap_or(f).to_owned(), std::fs::read_to_string(f).expect(f)))
        .collect();
    if shaders.is_empty() {
        shaders.push(("mvfg.hlsl".to_owned(), SOURCE.to_owned()));
    }
    let rows = named("MVFG_ROWS").parse().unwrap_or(720);
    let folder = std::env::var_os("MVFG_PICTURES").map(std::path::PathBuf::from);
    let (size, render) = sizes(rows);
    let mut generators = Vec::new();
    for (name, source) in &shaders {
        let Some(shared) = card.passes(source) else { return };
        generators.push((name, Generator::new(&card, shared, size, render)));
    }
    println!(
        "{}x{} from {}x{}; dB against the true picture (whole: mean and worst of the generated ones), at edges, where \
         one frame at most shows it; mean difference in the worst 0.5% of blocks; the worst miss of its time, in shown \
         steps; the least move between two shown pictures against the true one; the worst difference at the middle; ms \
         on this device",
        size[0], size[1], render[0], render[1]
    );
    println!("{:24} {:2} {:22} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>7}", "scene", "x", "shader", "mean", "worst", "edge", "hole", "blocks", "late", "moved", "middle", "ms");
    let mut sums = vec![[0.0f32; 4]; generators.len()];
    let mut count = 0.0;
    for (scene, how) in scenes(&named("MVFG_SCENES")) {
        let drawn = Drawn::new(&scene, how, rows, &[1, 2, 3, 4, 5], 3);
        let inputs = [0, 1].map(|i| Inputs::new(&card, &drawn.given[i], size, render));
        for (each, cut) in (1..=MOST as usize).flat_map(|each| [(each, false), (each, true)]) {
            for (n, (shader, generator)) in generators.iter().enumerate() {
                let m = measure(generator, &drawn, &inputs, each, cut);
                println!(
                    "{:24} {:2} {:22} {:8.4} {:8.4} {:6.2} {:6.2} {:6.2} {:6.2} {:6.2} {:6.2} {:7.1}",
                    drawn.name() + if cut { ", cut" } else { "" },
                    each + 1,
                    shader,
                    average(&m.whole),
                    least(&m.whole),
                    average(&m.edge),
                    average(&m.hole),
                    average(&m.blocks),
                    most(&m.late),
                    m.moved,
                    most(&m.middle),
                    m.ms
                );
                if cut {
                    continue;
                }
                for (sum, v) in sums[n].iter_mut().zip([&m.whole, &m.edge, &m.hole, &m.blocks]) {
                    let v = average(v);
                    *sum += if v.is_nan() { 0.0 } else { v };
                }
                if let Some(folder) = &folder
                    && (each == 3 || each == 1)
                {
                    for (k, picture) in m.made.iter().enumerate() {
                        ppm(folder, &format!("{}-{}x-{}-{shader}", drawn.name(), each + 1, k + 1), picture, size);
                    }
                }
            }
            count += if cut { 0.0 } else { 1.0 };
        }
        if let Some(folder) = &folder {
            for (name, picture) in [("a", &drawn.given[0].picture), ("b", &drawn.given[1].picture)] {
                ppm(folder, &format!("{}-{name}", drawn.name()), picture, size);
            }
            for k in [1, 2, 3] {
                ppm(folder, &format!("{}-true-{k}", drawn.name()), &drawn.truth[&sixtieth(k, 4)].picture, size);
            }
        }
    }
    for ((shader, _), sum) in generators.iter().zip(sums) {
        let [whole, edge, hole, blocks] = sum.map(|v| v / count);
        println!("all: {shader:22} whole {whole:.3} edge {edge:.3} hole {hole:.3} blocks {blocks:.3}");
    }
}

/// Temporary: the time of each pass with each of `MVFG_SHADER`'s, in turn, against the first.
#[test]
#[ignore]
fn the_time_of_each_pass() {
    use crate::mvfg::stamps::HEAP;
    let named = |name: &str| std::env::var(name).unwrap_or_default();
    let Some(card) = Card::new() else { return };
    let rows: u32 = named("MVFG_ROWS").parse().unwrap_or(720);
    let rounds: usize = named("MVFG_ROUNDS").parse().unwrap_or(15);
    let (size, render) = sizes(rows);
    let list = named("MVFG_SHADER");
    let files: Vec<&str> = list.split(';').filter(|f| !f.is_empty()).collect();
    let generators: Vec<Generator> = files
        .iter()
        .map(|f| {
            let source = std::fs::read_to_string(f).unwrap();
            let started = std::time::Instant::now();
            let passes = card.passes(&source).expect("compiles");
            println!("COMPILE {f} {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
            Generator::new(&card, passes, size, render)
        })
        .collect();
    let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 512, NodeMask: 0 };
    let mut heap: Option<ID3D12QueryHeap> = None;
    // SAFETY: plain creation of a query heap, and the queue's own clock.
    let every = unsafe {
        card.device.CreateQueryHeap(&desc, &mut heap).unwrap();
        card.queue.GetTimestampFrequency().unwrap() as f64
    };
    let heap = heap.unwrap();
    let back = card.buffer(512 * 8, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
    const NAMES: [&str; 9] = ["clear", "prep", "keys", "scatter", "down", "up", "resolve", "interface", "still"];
    for (scene, how) in scenes(&named("MVFG_SCENES")) {
        let drawn = Drawn::new(&scene, how, rows, &[1], 1);
        let inputs = [0, 1].map(|i| Inputs::new(&card, &drawn.given[i], size, render));
        for (each, cut) in [(1usize, false), (3, false)] {
        let mut ms = vec![vec![Vec::new(); 10]; files.len()];
        for round in 0..rounds {
            for k in 0..files.len() {
                let n = (k + round) % files.len();
                let moved = [0, 1].map(|i| (JITTER[i], (!cut || i == 1).then(|| drawn.scene.between(size, i as f32))));
                generators[n].frame(&inputs[0], moved[0], each, true, how);
                HEAP.with(|h| *h.borrow_mut() = Some((heap.clone(), Vec::new())));
                generators[n].frame(&inputs[1], moved[1], each, false, how);
                let passes = HEAP.with(|h| h.borrow_mut().take()).unwrap().1;
                // SAFETY: the stamps were written by a run that was waited for; a readback buffer of 256 of them.
                let at: Vec<u64> = card.run_and(|list| unsafe {
                    list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, passes.len() as u32, &back, 0)
                }, || unsafe {
                    let mut data = std::ptr::null_mut();
                    back.Map(0, None, Some(&mut data)).unwrap();
                    let got = std::slice::from_raw_parts(data.cast::<u64>(), passes.len()).to_vec();
                    back.Unmap(0, None);
                    got
                });
                let mut own = [0.0f64; 10];
                for (i, &pass) in passes.iter().enumerate().skip(1) {
                    let t = (at[i] - at[i - 1]) as f64 / every * 1e3;
                    own[pass] += t;
                    own[9] += t;
                }
                for (i, t) in own.iter().enumerate() {
                    ms[n][i].push(*t);
                }
            }
        }
        for n in 0..files.len() {
            let mut line = String::new();
            for i in [1usize, 8, 0, 2, 3, 4, 5, 6, 9] {
                let mut ratio: Vec<f64> = ms[n][i].iter().zip(&ms[0][i]).map(|(a, b)| a / b).collect();
                ratio.sort_by(f64::total_cmp);
                let least = ms[n][i].iter().copied().fold(f64::MAX, f64::min);
                line += &format!(" {} {least:.1} x{:.3}", if i == 9 { "all" } else { NAMES[i] }, ratio[ratio.len() / 2]);
            }
            println!("PASS {rows} {:28} {}x {:10}{line}", drawn.name() + if cut { ", cut" } else { "" }, each + 1, files[n].rsplit(['/', '\\']).next().unwrap());
        }
        }
    }
}

impl Card {
    /// `run`, then what `after` reads.
    fn run_and<T>(&self, record: impl FnOnce(&ID3D12GraphicsCommandList), after: impl FnOnce() -> T) -> T {
        self.run(record);
        after()
    }
}

/// Temporary: how long the compiler takes for each pass of each of `MVFG_SHADER`'s, the least of nine.
#[test]
#[ignore]
fn the_time_to_compile() {
    let list = std::env::var("MVFG_SHADER").unwrap_or_default();
    for pass in 0..9 {
        for f in list.split(';').filter(|f| !f.is_empty()) {
            let source = pass_source(pass, &std::fs::read_to_string(f).unwrap(), 0);
            let mut ms: Vec<f64> = (0..9)
                .map(|_| {
                    let started = std::time::Instant::now();
                    crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1")).expect("compiles");
                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!("COMPILE pass {pass} {:12} least {:.1} middle {:.1} ms", f.rsplit(['/', '\\']).next().unwrap(), ms[0], ms[4]);
        }
    }
}
