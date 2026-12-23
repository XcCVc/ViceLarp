//! Whole presents of the title's while MVFG's passes are compiled, on the host device (a card, or Windows' software
//! one) and a swap chain of a hidden window's. In a process of its own: frame generation's state is the process's.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_COMMON;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory4,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
use windows::core::w;

use super::*;
use crate::mvfg::pictures::TwoFrames;
use crate::resource::HostTexture;

const CHILD: &str = "LARP_PASSES_TEST_CHILD";
const NAME: &str = "dlssfg::passes_tests::no_present_waits_for_mvfgs_passes";

/// MVFG turned on with nothing made ahead, as when it is picked in the menu: no present waits for the passes, the
/// title's frames are shown as they are and counted so, and the first frame generated to starts anew. From then on the
/// pictures are those of a run that had the passes from the start.
#[test]
fn no_present_waits_for_mvfgs_passes() {
    if std::env::var_os(CHILD).is_some() {
        return presents();
    }
    // (Wine's own swap chain faults on another D3D12's queue, and its debugger then keeps the process for good.)
    if crate::host::on_wine() {
        eprintln!("skipped: Windows checks this");
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", NAME, "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        // (Nothing here traces rays.)
        .env("LARP_ALLOW_NO_RT", "1")
        .output()
        .expect("the test binary started again");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    println!("{said}");
    // One test run: a name that matches none passes with 0.
    assert!(out.status.success() && said.contains("1 passed;"), "{said}");
}

fn swap_chain(host: &Host, size: [u32; 2], format: DXGI_FORMAT) -> windows::core::Result<IDXGISwapChain3> {
    let (width, height) = (size[0] as i32, size[1] as i32);
    // SAFETY: a predefined class; the window lives as long as the process. The swap chain is on the host's queue.
    unsafe {
        let window: HWND =
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("larp"), WS_POPUP, 0, 0, width, height, None, None, None, None)?;
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: crate::host::swap_chain_flags().0 as u32,
            ..Default::default()
        };
        host.with_queue(crate::queues::GRAPHICS, |queue| factory.CreateSwapChainForHwnd(queue, window, &desc, None, None))?
            .cast()
    }
}

struct Title<'a> {
    host: &'a Host,
    swap_chain: IDXGISwapChain3,
    frames: &'a TwoFrames,
    shown: [HostTexture; 2],
}

impl Title<'_> {
    /// Frame `i` of the two, dispatched and presented: whether it was shown by us, and how long the title's thread was
    /// in the present.
    fn present(&self, i: usize, reset: bool) -> (bool, Duration) {
        let frame = self.frames.frame(i);
        let (_, depth_for) = describe(frame.depth);
        let (_, vectors_for) = describe(frame.vectors);
        let render = self.frames.render;
        let fov_degrees = 60.0f32;
        *held(&SUBMITTED) = Some(Inputs {
            copies: Arc::new(InputCopies {
                depth: frame.depth.clone(),
                vectors: frame.vectors.clone(),
                made_for: [depth_for, vectors_for],
            }),
            render,
            vectors_size: render,
            vectors_scale: [render[0] as f32, render[1] as f32],
            jitter: frame.jitter,
            reset,
            planes: TwoFrames::PLANES,
            fov: fov_degrees.to_radians(),
            depth_inverted: true,
            vectors_jittered: false,
            vectors_at_output: false,
            camera: Some(Camera {
                matrix: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
                near: TwoFrames::PLANES[1],
                far: TwoFrames::PLANES[0],
                fov_degrees,
                aspect: 16.0 / 9.0,
            }),
        });
        let size = self.frames.size;
        let started = Instant::now();
        let ours = present(self.host, &self.swap_chain, &self.shown[i], &[], size, size, TwoFrames::FORMAT, false);
        let took = started.elapsed();
        if !ours {
            // The caller's part: it presents the frame itself.
            assert!(self.host.present_swap_chain(&self.swap_chain).is_ok());
        }
        (ours, took)
    }

    /// The picture generated between the two frames, from a start anew.
    fn between(&self) -> Vec<[f32; 3]> {
        let before = GENERATED[Generator::Mvfg.index()].load(Relaxed);
        assert!(self.present(0, true).0);
        assert_eq!(GENERATED[Generator::Mvfg.index()].load(Relaxed), before, "nothing is generated to a frame that starts anew");
        assert!(self.present(1, false).0);
        assert_eq!(GENERATED[Generator::Mvfg.index()].load(Relaxed), before + 1);
        let mut presenting = held(&PRESENTING);
        let p = presenting.as_mut().expect("frame generation is on");
        p.wait();
        self.frames.read(&p.pictures.as_ref().expect("its pictures").generated[0], PICTURE_REST)
    }
}

fn presents() {
    let Some(host) = crate::host::host() else {
        println!("skipped: no host device");
        return;
    };
    let frames = TwoFrames::on(&host.device, 360);
    let swap_chain = match swap_chain(host, frames.size, TwoFrames::FORMAT) {
        Ok(swap_chain) => swap_chain,
        Err(e) => {
            println!("skipped: no swap chain ({e})");
            return;
        }
    };
    let shown = [0, 1].map(|i| HostTexture::new(frames.frame(i).picture.clone(), D3D12_RESOURCE_STATE_COMMON.0 as u32));
    let title = Title { host, swap_chain, frames: &frames, shown };
    OFFERED[Generator::Mvfg.index()].set(Ok(crate::mvfg::MOST)).expect("asked nobody yet");
    ask_generator(Some(3));
    assert_eq!(ask(1), 1);

    // (The inputs of the frame it is turned on at are let go: [`switch`].)
    assert!(!title.present(1, false).0);
    assert_eq!(NO_INPUTS.load(Relaxed), 1);
    let turned_on = Instant::now();
    let (mut plain, mut longest, mut i) = (0, Duration::ZERO, 0);
    let (ready, first) = loop {
        let (ours, took) = title.present(i, false);
        if ours {
            break (turned_on.elapsed(), took);
        }
        plain += 1;
        longest = longest.max(took);
        assert!(held(&PRESENTING).as_ref().is_some_and(|p| p.waiting.is_empty() && p.anew), "nothing waits to be shown");
        assert!(turned_on.elapsed() < Duration::from_secs(180), "the passes never came");
        i = 1 - i;
        std::thread::sleep(Duration::from_millis(5));
    };
    println!(
        "PRESENT turned on: {plain} frames shown as they are, the longest present of them {longest:.1?}; the first of \
         ours after {ready:.1?}, its present {first:.1?}"
    );
    assert_eq!(PASSES_AWAITED.load(Relaxed), plain, "every one of them is counted as what it was");
    assert_eq!(GENERATED[Generator::Mvfg.index()].load(Relaxed), 0, "no picture is counted that nobody made");
    assert_eq!(LATELY.load(Relaxed) & 1, 0, "nor is the first of ours, which starts anew, generated to");
    assert!(plain > 1, "the passes were there at once: nothing was looked at");
    assert!(longest * 4 < ready, "a present waited for the passes: {longest:?} of {ready:?}");
    let picture = title.between();

    // Off and on again: the passes are there from the start now.
    ask(0);
    assert!(!title.present(0, false).0);
    assert_eq!(generated_each(), 0);
    ask(1);
    assert!(!title.present(1, false).0, "without its inputs, as above");
    assert!(title.present(0, false).0, "nothing to wait for");
    assert_eq!(PASSES_AWAITED.load(Relaxed), plain);
    assert!(title.between() == picture, "another picture than where the passes were there from the start");
    println!("PRESENT the picture generated is the same as with the passes there from the start");
}
