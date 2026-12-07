//! 4:2:0 to BGRA conversion for the Reels player: [`Layout::I420`] (three
//! planes, what a software decode writes) and [`Layout::Nv12`] (two planes,
//! what a hardware decode downloads), limited range BT.601 or BT.709, with
//! chroma repeated over each 2x2 block as swscale's unscaled converter does.
//!
//! Uses AVX2 when the CPU has it (detected at run time: the release floor on
//! Windows x86-64 is `x86-64-v2`, which has no AVX2), NEON on ARM64, and a
//! plain scalar path otherwise (older x86-64). Measured at 0.77 ms per
//! 1080x1920 frame with AVX2 (2026-11-22), and 0.54 ms with NEON against
//! 6.04 ms scalar (Snapdragon X, 2026-12-07).

use snob_engine::platform::ffmpeg::play::Layout;

/// Color matrix for limited-range YCbCr to BGRA conversion.
#[derive(Debug, Clone, Copy)]
pub struct Matrix {
    /// Q15 coefficients for the AVX2 and NEON paths: Y gain past 1, V to R past 1,
    /// U to G, V to G, U to B past 2.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    y: i16,
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    rv: i16,
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    gu: i16,
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    gv: i16,
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    bu: i16,
    /// The same coefficients as floats for the scalar path.
    f: [f32; 5],
}

impl Matrix {
    /// BT.709 when `bt709` is true, else BT.601.
    pub fn of(bt709: bool) -> Self {
        let (y, rv, gu, gv, bu) = if bt709 {
            (1.164384, 1.792741, 0.213249, 0.532909, 2.112402)
        } else {
            (1.164384, 1.596027, 0.391762, 0.812968, 2.017232)
        };
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        let q = |x: f64| (x * 32768.0).round() as i16;
        Self {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            y: q(y - 1.0),
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            rv: q(rv - 1.0),
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            gu: q(-gu),
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            gv: q(-gv),
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            bu: q(bu - 2.0),
            f: [y as f32, rv as f32, gu as f32, gv as f32, bu as f32],
        }
    }
}

/// Converts a `width` by `height` 4:2:0 frame in `src` into a newly
/// allocated BGRA buffer without zeroing it first.
///
/// # Panics
/// Panics if `width` or `height` is odd, or if `src` is shorter than one
/// 4:2:0 frame of that size.
pub fn convert(
    layout: Layout,
    matrix: &Matrix,
    src: &[u8],
    width: usize,
    height: usize,
) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let out_bytes = width * height * 4;
    let mut out = Vec::with_capacity(out_bytes);
    // SAFETY: `convert_raw` writes all `out_bytes` bytes of `out`'s spare
    // capacity, after checking `width`, `height` and `src.len()`.
    unsafe {
        convert_raw(layout, matrix, src, width, height, out.as_mut_ptr());
        out.set_len(out_bytes);
    }
    out
}

/// Plain scalar conversion into `out` (`width * height * 4` bytes).
pub fn convert_scalar(
    layout: Layout,
    matrix: &Matrix,
    src: &[u8],
    width: usize,
    height: usize,
    out: &mut [u8],
) {
    if width == 0 || height == 0 {
        return;
    }
    let needed = frame_bytes(width, height);
    assert!(
        width.is_multiple_of(2) && height.is_multiple_of(2),
        "4:2:0 dimensions must be even: {width}x{height}"
    );
    assert!(
        src.len() >= needed,
        "source buffer too short: {} < {needed}",
        src.len()
    );
    assert!(
        out.len() >= width * height * 4,
        "output buffer too short: {} < {}",
        out.len(),
        width * height * 4
    );
    let y = &src[..width * height];
    let c = &src[width * height..];
    for row in 0..height {
        // SAFETY: `out` has at least `width * height * 4` writable bytes, and
        // `row < height` with `from = 0`.
        unsafe {
            scalar_row(
                layout,
                matrix,
                y,
                c,
                width,
                height,
                row,
                0,
                out.as_mut_ptr(),
            );
        }
    }
}

fn frame_bytes(width: usize, height: usize) -> usize {
    width * height + 2 * (width / 2) * (height / 2)
}

/// # Safety
/// `out` must point to at least `width * height * 4` writable bytes.
unsafe fn convert_raw(
    layout: Layout,
    matrix: &Matrix,
    src: &[u8],
    width: usize,
    height: usize,
    out: *mut u8,
) {
    let needed = frame_bytes(width, height);
    assert!(
        width.is_multiple_of(2) && height.is_multiple_of(2),
        "4:2:0 dimensions must be even: {width}x{height}"
    );
    assert!(
        src.len() >= needed,
        "source buffer too short: {} < {needed}",
        src.len()
    );
    let y = &src[..width * height];
    let c = &src[width * height..];
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 is present; `width` and `height` are even, `y` and `c`
        // hold a whole frame, and `out` has `width * height * 4` writable bytes.
        unsafe {
            avx2::frame(layout, matrix, y, c, width, height, out);
        }
        return;
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is part of every ARM64 target; the sizes are the
        // caller's, as this function's contract says.
        unsafe { neon::frame(layout, matrix, y, c, width, height, out) };
    }
    #[cfg(not(target_arch = "aarch64"))]
    for row in 0..height {
        // SAFETY: caller guarantees `out` has `width * height * 4` writable bytes.
        unsafe {
            scalar_row(layout, matrix, y, c, width, height, row, 0, out);
        }
    }
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// # Safety
/// `out` must point to at least `width * height * 4` writable bytes, `row < height`,
/// `from <= width`, and `y` / `c` must hold a full `width` by `height` 4:2:0 frame.
#[allow(clippy::too_many_arguments)]
unsafe fn scalar_row(
    layout: Layout,
    matrix: &Matrix,
    y: &[u8],
    c: &[u8],
    width: usize,
    height: usize,
    row: usize,
    from: usize,
    out: *mut u8,
) {
    let [ky, rv, gu, gv, bu] = matrix.f;
    let cw = width / 2;
    let v_plane = cw * (height / 2);
    for x in from..width {
        let (u, v) = match layout {
            Layout::I420 => {
                let i = (row / 2) * cw + x / 2;
                (c[i], c[v_plane + i])
            }
            Layout::Nv12 => {
                let i = (row / 2) * width + (x / 2) * 2;
                (c[i], c[i + 1])
            }
        };
        let yy = (f32::from(y[row * width + x]) - 16.0) * ky;
        let (u, v) = (f32::from(u) - 128.0, f32::from(v) - 128.0);
        let px = [
            clamp_u8(yy + bu * u),
            clamp_u8(yy - gu * u - gv * v),
            clamp_u8(yy + rv * v),
            255,
        ];
        // SAFETY: `(row * width + x) * 4 + 4 <= width * height * 4`, inside `out`.
        unsafe {
            std::ptr::copy_nonoverlapping(px.as_ptr(), out.add((row * width + x) * 4), 4);
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use std::arch::x86_64::*;

    use super::{Layout, Matrix, scalar_row};

    /// # Safety
    /// Requires AVX2 support on the CPU. `width` and `height` must be even,
    /// `y` must have at least `width * height` bytes, `c` at least
    /// `2 * (width / 2) * (height / 2)` bytes, and `out` at least
    /// `width * height * 4` writable bytes.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn frame(
        layout: Layout,
        matrix: &Matrix,
        y: &[u8],
        c: &[u8],
        width: usize,
        height: usize,
        out: *mut u8,
    ) {
        let whole = width / 16 * 16;
        let cw = width / 2;
        let v_plane = cw * (height / 2);
        // SAFETY: caller guarantees AVX2 support and valid slice/buffer sizes
        // covering every 16-pixel load/store and scalar tail.
        unsafe {
            let k = |x: i16| _mm256_set1_epi16(x);
            let (ky, krv, kgu, kgv, kbu) = (
                k(matrix.y),
                k(matrix.rv),
                k(matrix.gu),
                k(matrix.gv),
                k(matrix.bu),
            );
            let sixteen = _mm256_set1_epi16(16 << 6);
            let half = _mm256_set1_epi16(128);
            let round = _mm256_set1_epi16(32);
            let zero = _mm256_setzero_si256();
            let max = _mm256_set1_epi16(255);
            // 0xff00 puts A = 255 in the high byte above R.
            let alpha = _mm256_set1_epi16(-256);
            let dup_i420 = _mm_setr_epi8(0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7);
            let dup_u = _mm_setr_epi8(0, 0, 2, 2, 4, 4, 6, 6, 8, 8, 10, 10, 12, 12, 14, 14);
            let dup_v = _mm_setr_epi8(1, 1, 3, 3, 5, 5, 7, 7, 9, 9, 11, 11, 13, 13, 15, 15);
            for row in 0..height {
                let yrow = y.as_ptr().add(row * width);
                let orow = out.add(row * width * 4);
                let mut x = 0;
                while x < whole {
                    let (u8s, v8s) = match layout {
                        Layout::I420 => {
                            let ci = (row / 2) * cw + x / 2;
                            let u = _mm_loadl_epi64(c.as_ptr().add(ci) as *const __m128i);
                            let v = _mm_loadl_epi64(c.as_ptr().add(v_plane + ci) as *const __m128i);
                            (_mm_shuffle_epi8(u, dup_i420), _mm_shuffle_epi8(v, dup_i420))
                        }
                        Layout::Nv12 => {
                            let uv = _mm_loadu_si128(
                                c.as_ptr().add((row / 2) * width + x) as *const __m128i
                            );
                            (_mm_shuffle_epi8(uv, dup_u), _mm_shuffle_epi8(uv, dup_v))
                        }
                    };
                    let yv = _mm256_cvtepu8_epi16(_mm_loadu_si128(yrow.add(x) as *const __m128i));
                    let u = _mm256_slli_epi16(_mm256_sub_epi16(_mm256_cvtepu8_epi16(u8s), half), 6);
                    let v = _mm256_slli_epi16(_mm256_sub_epi16(_mm256_cvtepu8_epi16(v8s), half), 6);
                    let y6 = _mm256_sub_epi16(_mm256_slli_epi16(yv, 6), sixteen);
                    let yy = _mm256_adds_epi16(y6, _mm256_mulhrs_epi16(y6, ky));
                    let r =
                        _mm256_adds_epi16(_mm256_adds_epi16(yy, v), _mm256_mulhrs_epi16(v, krv));
                    let g = _mm256_adds_epi16(
                        _mm256_adds_epi16(yy, _mm256_mulhrs_epi16(u, kgu)),
                        _mm256_mulhrs_epi16(v, kgv),
                    );
                    let b = _mm256_adds_epi16(
                        _mm256_adds_epi16(_mm256_adds_epi16(yy, u), u),
                        _mm256_mulhrs_epi16(u, kbu),
                    );
                    let fin = |val: __m256i| {
                        _mm256_min_epi16(
                            _mm256_max_epi16(
                                _mm256_srai_epi16(_mm256_adds_epi16(val, round), 6),
                                zero,
                            ),
                            max,
                        )
                    };
                    let (r, g, b) = (fin(r), fin(g), fin(b));
                    let bg = _mm256_or_si256(b, _mm256_slli_epi16(g, 8));
                    let ra = _mm256_or_si256(r, alpha);
                    let lo = _mm256_unpacklo_epi16(bg, ra);
                    let hi = _mm256_unpackhi_epi16(bg, ra);
                    _mm256_storeu_si256(
                        orow.add(x * 4) as *mut __m256i,
                        _mm256_permute2x128_si256(lo, hi, 0x20),
                    );
                    _mm256_storeu_si256(
                        orow.add(x * 4 + 32) as *mut __m256i,
                        _mm256_permute2x128_si256(lo, hi, 0x31),
                    );
                    x += 16;
                }
                if whole < width {
                    scalar_row(layout, matrix, y, c, width, height, row, whole, out);
                }
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::*;

    use super::{Layout, Matrix, scalar_row};

    /// # Safety
    /// `width` and `height` must be even, `y` must have at least
    /// `width * height` bytes, `c` at least `2 * (width / 2) * (height / 2)`
    /// bytes, and `out` at least `width * height * 4` writable bytes.
    #[target_feature(enable = "neon")]
    pub(super) unsafe fn frame(
        layout: Layout,
        matrix: &Matrix,
        y: &[u8],
        c: &[u8],
        width: usize,
        height: usize,
        out: *mut u8,
    ) {
        let whole = width / 16 * 16;
        let cw = width / 2;
        let v_plane = cw * (height / 2);
        // SAFETY: the caller guarantees the slice and buffer sizes, which
        // cover every 16-pixel load and store and the scalar tail.
        unsafe {
            let sixteen = vdupq_n_s16(16 << 6);
            let half = vdupq_n_s16(128);
            let alpha = vdupq_n_u8(255);
            for row in 0..height {
                let yrow = y.as_ptr().add(row * width);
                let orow = out.add(row * width * 4);
                let mut x = 0;
                while x < whole {
                    let (u8s, v8s) = match layout {
                        Layout::I420 => {
                            let ci = (row / 2) * cw + x / 2;
                            (
                                vld1_u8(c.as_ptr().add(ci)),
                                vld1_u8(c.as_ptr().add(v_plane + ci)),
                            )
                        }
                        Layout::Nv12 => {
                            let uv = vld2_u8(c.as_ptr().add((row / 2) * width + x));
                            (uv.0, uv.1)
                        }
                    };
                    // Eight chroma samples, each for two pixels across.
                    let u = vshlq_n_s16::<6>(vsubq_s16(vreinterpretq_s16_u16(vmovl_u8(u8s)), half));
                    let v = vshlq_n_s16::<6>(vsubq_s16(vreinterpretq_s16_u16(vmovl_u8(v8s)), half));
                    let r_c = vqaddq_s16(v, vqrdmulhq_n_s16(v, matrix.rv));
                    let g_c =
                        vqaddq_s16(vqrdmulhq_n_s16(u, matrix.gu), vqrdmulhq_n_s16(v, matrix.gv));
                    let b_c = vqaddq_s16(vqaddq_s16(u, u), vqrdmulhq_n_s16(u, matrix.bu));
                    let ys = vld1q_u8(yrow.add(x));
                    let luma = |half_of: uint8x8_t| {
                        let y6 = vsubq_s16(
                            vshlq_n_s16::<6>(vreinterpretq_s16_u16(vmovl_u8(half_of))),
                            sixteen,
                        );
                        vqaddq_s16(y6, vqrdmulhq_n_s16(y6, matrix.y))
                    };
                    let (lo, hi) = (luma(vget_low_u8(ys)), luma(vget_high_u8(ys)));
                    // Rounded, shifted back and held to a byte in one step.
                    let px = |chroma: int16x8_t| {
                        vcombine_u8(
                            vqrshrun_n_s16::<6>(vqaddq_s16(lo, vzip1q_s16(chroma, chroma))),
                            vqrshrun_n_s16::<6>(vqaddq_s16(hi, vzip2q_s16(chroma, chroma))),
                        )
                    };
                    vst4q_u8(
                        orow.add(x * 4),
                        uint8x16x4_t(px(b_c), px(g_c), px(r_c), alpha),
                    );
                    x += 16;
                }
                if whole < width {
                    scalar_row(layout, matrix, y, c, width, height, row, whole, out);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_and_scalar_paths_agree_within_one_for_both_layouts_and_matrices() {
        // 40 is not a multiple of 16, exercising both the fast loop and its scalar tail.
        for (width, height) in [(16, 4), (40, 6), (2, 2), (34, 8)] {
            for layout in [Layout::I420, Layout::Nv12] {
                for bt709 in [false, true] {
                    let len = frame_bytes(width, height);
                    let src: Vec<u8> = (0..len).map(|i| ((i * 37 + 13) % 256) as u8).collect();
                    let matrix = Matrix::of(bt709);
                    let fast = convert(layout, &matrix, &src, width, height);
                    let mut plain = vec![0u8; width * height * 4];
                    convert_scalar(layout, &matrix, &src, width, height, &mut plain);
                    assert_eq!(fast.len(), plain.len());
                    let worst = fast
                        .iter()
                        .zip(&plain)
                        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                        .max()
                        .unwrap();
                    assert!(
                        worst <= 1,
                        "{width}x{height} {layout:?} bt709={bt709}: worst diff {worst}"
                    );
                }
            }
        }
    }

    #[test]
    fn extreme_yuv_corners_agree_between_fast_and_scalar() {
        let (width, height) = (32, 2);
        let corners: &[(u8, u8, u8)] = &[
            (0, 0, 0),
            (16, 128, 128),
            (235, 128, 128),
            (255, 255, 255),
            (255, 0, 255),
            (255, 255, 0),
            (0, 255, 255),
            (128, 128, 128),
        ];
        for bt709 in [false, true] {
            let matrix = Matrix::of(bt709);
            for &(yv, uv, vv) in corners {
                let mut i420 = vec![yv; width * height];
                i420.extend(std::iter::repeat_n(uv, (width / 2) * (height / 2)));
                i420.extend(std::iter::repeat_n(vv, (width / 2) * (height / 2)));
                let fast = convert(Layout::I420, &matrix, &i420, width, height);
                let mut plain = vec![0u8; width * height * 4];
                convert_scalar(Layout::I420, &matrix, &i420, width, height, &mut plain);
                let worst = fast
                    .iter()
                    .zip(&plain)
                    .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                    .max()
                    .unwrap();
                assert!(
                    worst <= 1,
                    "corner ({yv},{uv},{vv}) bt709={bt709}: worst {worst}"
                );
                // Alpha channel is always 255.
                assert!(fast.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
            }
        }
    }

    #[test]
    fn every_luma_against_a_grid_of_chroma_agrees_with_scalar_in_both_layouts() {
        // Two pixels across for each Y, so each chroma sample covers one Y.
        let (width, height) = (512, 2);
        let y: Vec<u8> = (0..height)
            .flat_map(|_| (0..width).map(|x| (x / 2) as u8))
            .collect();
        let chroma = (width / 2) * (height / 2);
        for bt709 in [false, true] {
            let matrix = Matrix::of(bt709);
            for u in (0..=255u8).step_by(15) {
                for v in (0..=255u8).step_by(15) {
                    let mut i420 = y.clone();
                    i420.extend(std::iter::repeat_n(u, chroma));
                    i420.extend(std::iter::repeat_n(v, chroma));
                    let mut nv12 = y.clone();
                    nv12.extend(std::iter::repeat_n([u, v], chroma).flatten());
                    let fast = convert(Layout::I420, &matrix, &i420, width, height);
                    assert_eq!(
                        fast,
                        convert(Layout::Nv12, &matrix, &nv12, width, height),
                        "u={u} v={v} bt709={bt709}"
                    );
                    let mut plain = vec![0u8; width * height * 4];
                    convert_scalar(Layout::I420, &matrix, &i420, width, height, &mut plain);
                    let worst = fast
                        .iter()
                        .zip(&plain)
                        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                        .max()
                        .unwrap();
                    assert!(worst <= 1, "u={u} v={v} bt709={bt709}: worst {worst}");
                }
            }
        }
    }

    #[test]
    fn limited_range_black_and_white_convert_to_bgra_black_and_white() {
        let matrix = Matrix::of(true);
        for (yv, expected) in [(16u8, [0u8, 0, 0, 255]), (235u8, [255, 255, 255, 255])] {
            let mut src = vec![yv; 16 * 2];
            src.extend(std::iter::repeat_n(128u8, 16));
            let bgra = convert(Layout::I420, &matrix, &src, 16, 2);
            for &px in bgra.as_chunks::<4>().0 {
                assert_eq!(px, expected);
            }
        }
    }

    #[test]
    fn i420_and_nv12_holding_the_same_planes_produce_identical_bgra() {
        let (width, height) = (36, 4);
        let y: Vec<u8> = (0..width * height)
            .map(|i| ((i * 29) % 256) as u8)
            .collect();
        let u: Vec<u8> = (0..(width / 2) * (height / 2))
            .map(|i| ((i * 53 + 17) % 256) as u8)
            .collect();
        let v: Vec<u8> = (0..(width / 2) * (height / 2))
            .map(|i| ((i * 97 + 41) % 256) as u8)
            .collect();
        let mut i420 = y.clone();
        i420.extend_from_slice(&u);
        i420.extend_from_slice(&v);
        let mut nv12 = y;
        for (uu, vv) in u.iter().zip(&v) {
            nv12.push(*uu);
            nv12.push(*vv);
        }
        let matrix = Matrix::of(true);
        assert_eq!(
            convert(Layout::I420, &matrix, &i420, width, height),
            convert(Layout::Nv12, &matrix, &nv12, width, height)
        );
    }

    proptest::proptest! {
        #[test]
        fn any_valid_frame_converts_without_panic_and_agrees_with_scalar(
            half_w in 1usize..=24,
            half_h in 1usize..=8,
            nv12 in proptest::bool::ANY,
            bt709 in proptest::bool::ANY,
            seed in 0u8..=255,
        ) {
            let (width, height) = (half_w * 2, half_h * 2);
            let layout = if nv12 { Layout::Nv12 } else { Layout::I420 };
            let len = frame_bytes(width, height);
            let src: Vec<u8> = (0..len)
                .map(|i| (i.wrapping_mul(31).wrapping_add(usize::from(seed)) & 0xff) as u8)
                .collect();
            let matrix = Matrix::of(bt709);
            let fast = convert(layout, &matrix, &src, width, height);
            let mut plain = vec![0u8; width * height * 4];
            convert_scalar(layout, &matrix, &src, width, height, &mut plain);
            let worst = fast
                .iter()
                .zip(&plain)
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
                .max()
                .unwrap_or(0);
            proptest::prop_assert!(worst <= 1, "worst diff {worst}");
        }
    }
}
