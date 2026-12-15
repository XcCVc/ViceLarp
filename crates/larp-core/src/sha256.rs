//! SHA-256 (FIPS 180-4), for the program's own file only: the published
//! releases are listed by this hash, and the workspace has no crate for it.
//!
//! `larp run` hashes `larp.exe` (about 21 MB) on the main thread before
//! the title starts, so the blocks go through the processor's SHA
//! instructions where it has them (every Ryzen, Intel since Ice Lake), and
//! through the plain rounds otherwise. Both give the same digest; the tests
//! hold them to each other and to the standard's vectors.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

const H0: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

/// The SHA-256 of `data`.
pub fn digest(data: &[u8]) -> [u8; 32] {
    digest_with(data, compress)
}

fn digest_with(data: &[u8], compress: fn(&mut [u32; 8], &[u8])) -> [u8; 32] {
    let mut state = H0;
    let whole = data.len() - data.len() % 64;
    compress(&mut state, &data[..whole]);
    // The rest, 0x80, zeros, and the length in bits: one block, or two when
    // the rest leaves no room for the length.
    let rest = &data[whole..];
    let mut tail = [0u8; 128];
    tail[..rest.len()].copy_from_slice(rest);
    tail[rest.len()] = 0x80;
    let end = if rest.len() < 56 { 64 } else { 128 };
    tail[end - 8..end].copy_from_slice(&(data.len() as u64).wrapping_mul(8).to_be_bytes());
    compress(&mut state, &tail[..end]);
    let mut out = [0u8; 32];
    for (bytes, word) in out.chunks_exact_mut(4).zip(state) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Runs whole 64-byte blocks through the state.
fn compress(state: &mut [u32; 8], blocks: &[u8]) {
    #[cfg(target_arch = "x86_64")]
    if ni::available() {
        // SAFETY: `available` saw SHA, SSE4.1 and SSSE3 on this processor,
        // the features `ni::compress` is compiled for.
        unsafe { ni::compress(state, blocks) };
        return;
    }
    portable(state, blocks);
}

/// The rounds as the standard writes them.
fn portable(state: &mut [u32; 8], blocks: &[u8]) {
    debug_assert_eq!(blocks.len() % 64, 0);
    for block in blocks.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
}

/// The rounds through the SHA extensions (`sha256rnds2`, `sha256msg1`,
/// `sha256msg2`), four rounds a step.
#[cfg(target_arch = "x86_64")]
mod ni {
    use super::K;
    use std::arch::x86_64::*;

    pub(super) fn available() -> bool {
        is_x86_feature_detected!("sha") && is_x86_feature_detected!("sse4.1") && is_x86_feature_detected!("ssse3")
    }

    /// # Safety
    /// The processor must have SHA, SSE4.1 and SSSE3 ([`available`]).
    #[target_feature(enable = "sha,sse2,ssse3,sse4.1")]
    pub(super) unsafe fn compress(state: &mut [u32; 8], blocks: &[u8]) {
        debug_assert_eq!(blocks.len() % 64, 0);
        // SAFETY: every load and store below reads or writes 16 bytes
        // inside a slice or array that holds them: `state` is 32 bytes and
        // is read and written at 0 and 16; each block from `chunks_exact(64)`
        // is 64 bytes, read at 0, 16, 32 and 48; `K` is 256 bytes, read at
        // 16 * step for step < 16. The unaligned forms take any address.
        unsafe {
            // Big-endian words in each 32-bit lane.
            let swap = _mm_set_epi64x(0x0c0d0e0f_08090a0b, 0x04050607_00010203);
            // The instructions keep the state as ABEF and CDGH.
            let abcd = _mm_loadu_si128(state.as_ptr().cast());
            let efgh = _mm_loadu_si128(state.as_ptr().add(4).cast());
            let cdab = _mm_shuffle_epi32(abcd, 0xb1);
            let hgfe = _mm_shuffle_epi32(efgh, 0x1b);
            let mut abef = _mm_alignr_epi8(cdab, hgfe, 8);
            let mut cdgh = _mm_blend_epi16(hgfe, cdab, 0xf0);
            for block in blocks.chunks_exact(64) {
                let (abef_in, cdgh_in) = (abef, cdgh);
                // The last four groups of the schedule, four words each.
                let mut w = [_mm_setzero_si128(); 4];
                for step in 0..16 {
                    let group = if step < 4 {
                        _mm_shuffle_epi8(_mm_loadu_si128(block.as_ptr().add(16 * step).cast()), swap)
                    } else {
                        let (w4, w3, w2, w1) = (w[step % 4], w[(step + 1) % 4], w[(step + 2) % 4], w[(step + 3) % 4]);
                        let sigma0 = _mm_sha256msg1_epu32(w4, w3);
                        _mm_sha256msg2_epu32(_mm_add_epi32(sigma0, _mm_alignr_epi8(w1, w2, 4)), w1)
                    };
                    w[step % 4] = group;
                    let words = _mm_add_epi32(group, _mm_loadu_si128(K.as_ptr().add(4 * step).cast()));
                    cdgh = _mm_sha256rnds2_epu32(cdgh, abef, words);
                    abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32(words, 0x0e));
                }
                abef = _mm_add_epi32(abef, abef_in);
                cdgh = _mm_add_epi32(cdgh, cdgh_in);
            }
            let feba = _mm_shuffle_epi32(abef, 0x1b);
            let dchg = _mm_shuffle_epi32(cdgh, 0xb1);
            _mm_storeu_si128(state.as_mut_ptr().cast(), _mm_blend_epi16(feba, dchg, 0xf0));
            _mm_storeu_si128(state.as_mut_ptr().add(4).cast(), _mm_alignr_epi8(dchg, feba, 8));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(hash: [u8; 32]) -> String {
        hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Bytes that are not a pattern, the same every run.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn matches_the_standard_vectors() {
        assert_eq!(hex(digest(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            hex(digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            hex(digest(
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
            )),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
        // A million 'a': many blocks, and a tail that is not a block's start.
        assert_eq!(
            hex(digest(&vec![b'a'; 1_000_000])),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        // 55, 56 and 64 bytes: the padding's three cases.
        assert_eq!(hex(digest(&[b'a'; 55])), "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318");
        assert_eq!(hex(digest(&[b'a'; 56])), "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a");
        assert_eq!(hex(digest(&[b'a'; 64])), "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb");
    }

    #[test]
    fn the_plain_rounds_match_the_standard_vectors() {
        let plain = |data: &[u8]| hex(digest_with(data, portable));
        assert_eq!(plain(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(plain(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(plain(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    /// Every length through two blocks and past, then larger ones: the
    /// instructions and the plain rounds agree byte for byte.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_instructions_match_the_plain_rounds() {
        if !ni::available() {
            eprintln!("this processor has no SHA instructions; only the plain rounds ran");
            return;
        }
        let data = noise(70_000);
        let lens = (0..=300).chain([511, 512, 513, 4096, 4159, 65_535, 70_000]);
        for len in lens {
            // SAFETY: `available` saw the features just above.
            let fast = digest_with(&data[..len], |state, blocks| unsafe { ni::compress(state, blocks) });
            assert_eq!(fast, digest_with(&data[..len], portable), "length {len}");
        }
    }

    /// Time per hash of a file the size of `larp.exe`, plain rounds and the
    /// path `digest` takes. `cargo test --release -p larp-core sha256 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_a_program_sized_file() {
        let data = noise(21_491_200);
        let median = |hash: &dyn Fn(&[u8]) -> [u8; 32]| {
            let mut times: Vec<f64> = (0..9)
                .map(|_| {
                    let start = std::time::Instant::now();
                    std::hint::black_box(hash(std::hint::black_box(&data)));
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        };
        let plain = median(&|data| digest_with(data, portable));
        let chosen = median(&digest);
        assert_eq!(digest(&data), digest_with(&data, portable));
        println!("sha256 of {} bytes: plain {plain:.1} ms, digest {chosen:.1} ms (median of 9)", data.len());
    }
}
