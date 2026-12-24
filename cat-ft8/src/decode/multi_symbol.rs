// Copyright 2026 Matt Franklin
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Multi-symbol detection (S. Franke, B. Somerville and J. Taylor, "The
//! FT4 and FT8 Communication Protocols", QEX, July/August 2020, §6) for
//! the decoder's multi-symbol attempt
//! ([`DecodeConfig::multi_symbol`](super::DecodeConfig::multi_symbol)): the
//! complex value of each tone of each symbol, taken from the slot's audio
//! at a candidate's refined frequency and time, rather than the
//! spectrogram's levels, so that neighbouring symbols can be summed
//! coherently (the waveform's phase is continuous from one symbol to the
//! next).
//!
//! The audio is mixed down so that the candidate sits at tone 3.5 (midway
//! between its fourth and fifth tones), filtered by a triangle of 119 taps
//! and decimated by 60, giving 32 values a symbol, and each symbol's tones
//! are taken by 32-point sums. Mixed down to that centre, every tone
//! advances half a turn a symbol. The frequency error left after the
//! candidate's refinement is measured on the Costas arrays and taken out.
//!
//! The audio is read as the front end reads it: a candidate's samples are
//! checked once, and if any is not finite or lies beyond ±2¹⁶ they are
//! taken through the front end's cleanup (0 for a non-finite sample, the
//! limit for one beyond it), so every attempt on a candidate sees the
//! same input.
//!
//! Only `f32` products and sums, tables and integer phases: no FMA, no
//! `f64`, no square root (ADR 0024, rule 3).

use super::fft::twiddle;
use super::frontend::{classify, within_limit, HOP, ROW_ORIGIN};
use super::math::{atan2_turns, floor_small};
use super::soft::fill_and_scale;
use super::sync::NOMINAL_START_ROW;
use super::tables::TWIDDLE_TURN;
use crate::ldpc::N;
use crate::symbols::{COSTAS, COSTAS_POSITIONS};
use crate::{NOMINAL_START_S, SAMPLES_PER_SYMBOL, SAMPLE_RATE, SYMBOL_COUNT, TONE_SPACING_HZ};

/// The tone values of every channel symbol, complex (`[re, im]`):
/// `cells[k][t]` is symbol k's tone t. Of a Costas symbol only its known
/// tone is used ([`TONES`]).
pub(crate) type Cells = [[[f32; 2]; 8]; SYMBOL_COUNT];

/// The tones each channel symbol may hold, as a bit mask: every tone of a
/// data symbol, the known tone of a Costas symbol.
pub(crate) const TONES: [u8; SYMBOL_COUNT] = {
    let mut m = [0xffu8; SYMBOL_COUNT];
    let mut a = 0;
    while a < COSTAS_POSITIONS.len() {
        let mut i = 0;
        while i < COSTAS.len() {
            m[COSTAS_POSITIONS[a] + i] = 1 << COSTAS[i];
            i += 1;
        }
        a += 1;
    }
    m
};

/// Decimated values a symbol.
const PER_SYMBOL: usize = 32;
/// Samples a decimated value: the decimation, and the length of each
/// half of the triangle filter.
const DECIMATION: usize = SAMPLES_PER_SYMBOL / PER_SYMBOL;
const _: () = assert!(DECIMATION * PER_SYMBOL == SAMPLES_PER_SYMBOL && DECIMATION % 4 == 0);

/// Entries of one turn of [`TWIDDLE_TURN`] (and of the FFT's twiddles that
/// [`twiddle`] reads).
const TURN: usize = TWIDDLE_TURN.len();
/// The 32-point sums' twiddles fall on the table's entries: tone t's
/// twiddle for decimated value j is (t − 3.5)(j + ½)/32 = (2t − 7)(2j +
/// 1)/128 turns.
const _: () = assert!(TURN % (4 * PER_SYMBOL) == 0);

/// Slot sample at which symbol 0 of a candidate at start row 0 begins: a
/// signal at the nominal start (0.5 s) starts at row
/// [`NOMINAL_START_ROW`], and each row is [`HOP`] samples later (the start
/// a decode's `dt` reports). Row r's window, two symbols from `ROW_ORIGIN
/// + HOP · r`, is then centred on the symbol starting there.
const ROW_ZERO_SYMBOL_START: i32 =
    (NOMINAL_START_S * SAMPLE_RATE as f32) as i32 - HOP as i32 * NOMINAL_START_ROW;
const _: () = assert!(
    ROW_ZERO_SYMBOL_START == (ROW_ORIGIN + SAMPLES_PER_SYMBOL / 2) as i32
        && HOP == SAMPLES_PER_SYMBOL / 2
);

/// 1 / the triangle filter's gain at tone t's offset from the centre, so
/// that every tone is read at the same gain.
///
/// The filter's response at f from its centre is (sin(πf/200) /
/// (60 sin(πf/12 000)))², within 2 × 10⁻⁵ of sinc²(f / 200 Hz). The inner
/// six entries are its inverse to 1.2 × 10⁻⁵. The outer pair's 1.04045 is
/// a rounding error in the table as first written (the inverse is
/// 1.040292, so tones 0 and 7 read 1.5 × 10⁻⁴ high), kept so that the
/// results are those measured with it; a later round that changes
/// results corrects it (tested).
pub(crate) static DROOP: [f32; 8] = [
    1.040_45, 1.020_33, 1.007_26, 1.000_80, 1.000_80, 1.007_26, 1.020_33, 1.040_45,
];

/// The 32-point sums' twiddles by decimated value j, the eight tones side
/// by side: `TONE_TWIDDLES[j][0][t]` and `[j][1][t]` are the two parts
/// ([cos, −sin]) of e^(−2πi (t − 3.5)(j + ½)/32), entries of
/// [`TWIDDLE_TURN`].
pub(crate) static TONE_TWIDDLES: [[[f32; 8]; 2]; PER_SYMBOL] = {
    let mut out = [[[0.0f32; 8]; 2]; PER_SYMBOL];
    let mut j = 0;
    while j < PER_SYMBOL {
        let mut t = 0;
        while t < 8 {
            // (t − 3.5)(j + ½)/32 turns, in entries of one turn.
            let at = (2 * t as i32 - 7) * (2 * j as i32 + 1) * (TURN / (4 * PER_SYMBOL)) as i32;
            let w = TWIDDLE_TURN[at.rem_euclid(TURN as i32) as usize];
            out[j][0][t] = w[0];
            out[j][1][t] = w[1];
            t += 1;
        }
        j += 1;
    }
    out
};

/// e^(−2πi · `phase` / 2³²), to the nearest lower entry of one turn
/// (1/1 920 of a turn).
#[inline(always)]
fn turn(phase: u32) -> [f32; 2] {
    twiddle(((u64::from(phase) * TURN as u64) >> 32) as usize)
}

/// Lanes of the mixing sums: samples taken four at a time, each lane with
/// its own sums, added in a fixed order.
const LANES: usize = 4;

/// The mixing oscillator over one block of [`DECIMATION`] samples, per
/// sample r: e^(−iωr) and r · e^(−iωr), as `[re, im, r·re, r·im]`.
struct Mixer {
    w: [[f32; 4]; DECIMATION],
}

impl Mixer {
    /// For a phase step of `step` (2⁻³² turns) a sample.
    fn new(step: u32) -> Self {
        let mut m = Mixer {
            w: [[0.0; 4]; DECIMATION],
        };
        for (r, w) in m.w.iter_mut().enumerate() {
            let t = turn(step.wrapping_mul(r as u32));
            *w = [t[0], t[1], r as f32 * t[0], r as f32 * t[1]];
        }
        m
    }
}

/// A block's four sums Σx·re, Σx·im, Σx·r·re, Σx·r·im against `m`: lane l
/// (samples l, l + 4, …) summed in sample order, then the lanes added in
/// order. Each sample's four products sit side by side, so a sample takes
/// one vector operation.
#[inline(always)]
fn dots(x: &[f32; DECIMATION], m: &Mixer) -> [f32; 4] {
    let mut acc = [[0.0f32; 4]; LANES];
    for (xs, ws) in x.chunks_exact(LANES).zip(m.w.chunks_exact(LANES)) {
        for l in 0..LANES {
            let (xl, w) = (xs[l], ws[l]);
            acc[l] = [
                acc[l][0] + xl * w[0],
                acc[l][1] + xl * w[1],
                acc[l][2] + xl * w[2],
                acc[l][3] + xl * w[3],
            ];
        }
    }
    let sum = |q: usize| ((acc[0][q] + acc[1][q]) + acc[2][q]) + acc[3][q];
    [sum(0), sum(1), sum(2), sum(3)]
}

/// The audio a candidate's blocks read: slot sample 0 on, the first `skip`
/// samples missing, and whether every sample the candidate reads is finite
/// and within ±2¹⁶ (then read as it is; otherwise each sample is taken as
/// the front end takes it).
struct Input<'a> {
    audio: &'a [f32],
    skip: usize,
    clean: bool,
}

/// One block of [`DECIMATION`] samples from slot sample `first`, mixed
/// down by `step` a sample from symbol 0's start `t0`: its sum, and its
/// sum weighted by each sample's place in the block (0 to 59), as complex
/// values. Samples before `skip` or past the audio read as zero.
#[inline(always)]
fn block_sums(
    input: &Input<'_>,
    first: i32,
    t0: i32,
    step: u32,
    m: &Mixer,
) -> ([f32; 2], [f32; 2]) {
    let Input { audio, skip, clean } = *input;
    let len = audio.len() as i32;
    let n = DECIMATION as i32;
    let [s0r, s0i, s1r, s1i] = if clean && first >= skip as i32 && first + n <= len {
        // A whole block inside the audio, read as it is.
        let block: &[f32; DECIMATION] = audio[first as usize..][..DECIMATION]
            .try_into()
            .expect("a slice of one block's length");
        dots(block, m)
    } else {
        let mut x = [0.0f32; DECIMATION];
        let (mut sanitised, mut clamped) = (0, 0);
        for (r, xr) in x.iter_mut().enumerate() {
            let i = first + r as i32;
            if i >= skip as i32 && i < len {
                *xr = classify(audio[i as usize], &mut sanitised, &mut clamped);
            }
        }
        dots(&x, m)
    };
    // The block's own phase.
    let w = turn(step.wrapping_mul((first - t0) as u32));
    (
        [s0r * w[0] - s0i * w[1], s0r * w[1] + s0i * w[0]],
        [s1r * w[0] - s1i * w[1], s1r * w[1] + s1i * w[0]],
    )
}

/// The tone values of every symbol into `cells`, for tone 0 at `f0_hz` and
/// symbol 0 starting at slot sample `t0` (`audio[0]` is slot sample 0;
/// samples before `skip` or past the audio read as zero; any sample not
/// finite or beyond ±2¹⁶ is read as the front end reads it). Returns the
/// symbols erased, as a set of channel symbols (bit k): those whose centre
/// lies outside the audio, whose cells are zero.
///
/// Decimated value j of a symbol starting at s is the triangle-weighted
/// sum (weights 1 to 60 and back, 119 taps) of the mixed audio centred on
/// sample s + 60 (j + ½); it is built from the sums of the two blocks of
/// 60 samples either side of that centre, each block's sums taken once
/// (the last block of a symbol is the first of the next).
pub(crate) fn tone_values(
    audio: &[f32],
    skip: usize,
    t0: i32,
    f0_hz: f32,
    cells: &mut Cells,
) -> u128 {
    let centre_hz = f0_hz + 3.5 * TONE_SPACING_HZ;
    // The phase step a sample, in 2⁻³² turns.
    let step = (centre_hz * (4_294_967_296.0 / SAMPLE_RATE as f32)) as u32;
    // A skip past the audio feeds no samples, as one at its end does.
    let skip = skip.min(audio.len());
    let len = audio.len() as i32;
    let n = DECIMATION as i32;
    // Every sample the candidate's blocks read, checked once.
    let first = (t0 - n / 2).clamp(skip as i32, len);
    let last = (t0 + (SAMPLES_PER_SYMBOL * SYMBOL_COUNT) as i32 + n / 2).clamp(first, len);
    let input = Input {
        audio,
        skip,
        clean: within_limit(&audio[first as usize..last as usize]),
    };
    let mixer = Mixer::new(step);
    let mut erased = 0u128;
    let mut values = [[0.0f32; 2]; PER_SYMBOL];
    // The last block's start and weighted sum, taken over by the next
    // symbol.
    let mut carried = (i32::MIN, [0.0f32; 2]);
    for (k, cell) in cells.iter_mut().enumerate() {
        let start = t0 + (SAMPLES_PER_SYMBOL * k) as i32;
        let centre = start + (SAMPLES_PER_SYMBOL / 2) as i32;
        if centre < skip as i32 || centre >= len {
            erased |= 1 << k;
            *cell = [[0.0; 2]; 8];
            continue;
        }
        // Block b starts at start + 30 + 60 b, b = −1..32: value j takes
        // block j − 1's rising weights and block j's falling ones.
        let mut rising = [0.0f32; 2];
        for b in -1..PER_SYMBOL as i32 {
            let first = start + n / 2 + n * b;
            if b == -1 && carried.0 == first {
                rising = carried.1;
                continue;
            }
            let (s0, s1) = block_sums(&input, first, t0, step, &mixer);
            if b == PER_SYMBOL as i32 - 1 {
                carried = (first, s1);
            }
            if b >= 0 {
                values[b as usize] = [
                    rising[0] + (60.0 * s0[0] - s1[0]),
                    rising[1] + (60.0 * s0[1] - s1[1]),
                ];
            }
            rising = s1;
        }
        // The eight tones side by side (a Costas symbol's known tone among
        // them, with the same products and sums).
        let (mut re, mut im) = ([0.0f32; 8], [0.0f32; 8]);
        for (v, w) in values.iter().zip(TONE_TWIDDLES.iter()) {
            for t in 0..8 {
                re[t] += v[0] * w[0][t] - v[1] * w[1][t];
                im[t] += v[0] * w[1][t] + v[1] * w[0][t];
            }
        }
        for t in 0..8 {
            cell[t] = [re[t] * DROOP[t], im[t] * DROOP[t]];
        }
    }
    erased
}

/// The multi-symbol attempt's soft bits for a candidate whose symbol 0
/// starts at slot sample `t0`, with tone 0 at `f0_hz`: [`tone_values`],
/// [`correct_frequency`], then [`soft_bits`] scaled to `target`. Out of
/// line, so that the tone values (5 056 bytes) are on the stack only while
/// it runs.
#[inline(never)]
pub fn candidate_soft_bits(
    audio: &[f32],
    skip: usize,
    t0: i32,
    f0_hz: f32,
    target: f32,
    llr: &mut [f32; N],
) {
    let mut cells = [[[0.0f32; 2]; 8]; SYMBOL_COUNT];
    let erased = tone_values(audio, skip, t0, f0_hz, &mut cells);
    correct_frequency(&mut cells, erased);
    soft_bits(&cells, erased, target, llr);
}

/// Soft bits from `cells` ([`tone_values`], `erased` its erasures) over
/// blocks of three symbols, scaled so that the mean magnitude over the bits
/// not erased is `target`; an erased symbol's bits are exactly 0.
///
/// Each data symbol is the middle of a block with its neighbours (data,
/// or a Costas symbol's known tone; an erased neighbour adds nothing). Its
/// tone t's metric is the largest power |L − X_t + R|² over the
/// neighbours' tones L and R (the middle symbol's sign turned, as the
/// signal advances half a turn a symbol at the centre): the block's
/// coherent sum for the likeliest tones beside t. Each bit's value is then
/// the largest metric among the tones whose Gray-coded bit is 0 minus the
/// largest among those whose bit is 1, as for the spectrogram's soft bits.
pub(crate) fn soft_bits(cells: &Cells, erased: u128, target: f32, llr: &mut [f32; N]) {
    let is_erased = |k: usize| erased >> k & 1 == 1;
    // A neighbour's values of the tones it may hold, in tone order, and
    // their count (an erased neighbour gives one zero).
    let held = |k: usize| -> ([[f32; 2]; 8], usize) {
        let mut v = [[0.0f32; 2]; 8];
        let mut n = 0;
        if !is_erased(k) {
            for (t, &c) in cells[k].iter().enumerate() {
                if TONES[k] >> t & 1 == 1 {
                    v[n] = c;
                    n += 1;
                }
            }
        }
        (v, n.max(1))
    };
    fill_and_scale(target, llr, |k, metric| {
        if is_erased(k) {
            return false;
        }
        // Data symbols lie inside the frame, so both neighbours exist.
        let (left, n_left) = held(k - 1);
        let (right, n_right) = held(k + 1);
        // The right neighbour's values as eight lanes, a short list padded
        // with its first entry (a repeat leaves the largest power as it
        // is: the maximum is exact in any order).
        let (mut rr, mut ri) = ([0.0f32; 8], [0.0f32; 8]);
        for c in 0..8 {
            let r = right[if c < n_right { c } else { 0 }];
            rr[c] = r[0];
            ri[c] = r[1];
        }
        for (m, x) in metric.iter_mut().zip(cells[k].iter()) {
            let mut best = [0.0f32; 8];
            for l in &left[..n_left] {
                let (pr, pi) = (l[0] - x[0], l[1] - x[1]);
                for c in 0..8 {
                    let (sr, si) = (pr + rr[c], pi + ri[c]);
                    let p = sr * sr + si * si;
                    best[c] = if p > best[c] { p } else { best[c] };
                }
            }
            let mut b = 0.0f32;
            for &v in best.iter() {
                b = if v > b { v } else { b };
            }
            *m = b;
        }
        true
    });
}

/// Symbol 0's first slot sample for a candidate at `start_row`, refined
/// by `frac_row` rows, to the nearest sample.
pub fn start_sample(start_row: i16, frac_row: f32) -> i32 {
    let x = ROW_ZERO_SYMBOL_START as f32 + HOP as f32 * (f32::from(start_row) + frac_row);
    floor_small(x + 0.5)
}

/// Measures the phase each symbol advances beyond half a turn from the
/// Costas arrays' consecutive symbols not erased (a frequency error δf
/// adds δf · T a symbol, T = 0.16 s), and rotates every symbol k's values
/// by −k times that, taking the error out of the coherent sums. Returns
/// the phase measured, in turns (0 with no pair to measure).
pub(crate) fn correct_frequency(cells: &mut Cells, erased: u128) -> f32 {
    let (mut re, mut im) = (0.0f32, 0.0f32);
    for &p in COSTAS_POSITIONS.iter() {
        for i in 0..COSTAS.len() - 1 {
            let k = p + i;
            if erased >> k & 1 == 1 || erased >> (k + 1) & 1 == 1 {
                continue;
            }
            let a = cells[k][usize::from(COSTAS[i])];
            let b = cells[k + 1][usize::from(COSTAS[i + 1])];
            // −b · conj(a): the advance less half a turn.
            re -= b[0] * a[0] + b[1] * a[1];
            im -= b[1] * a[0] - b[0] * a[1];
        }
    }
    if re == 0.0 && im == 0.0 {
        return 0.0;
    }
    let theta = atan2_turns(im, re);
    // −θ a symbol, in 2⁻³² turns.
    let step = (-theta * 4_294_967_296.0) as i64 as u32;
    for (k, cell) in cells.iter_mut().enumerate() {
        // e^(−2πi θ k).
        let w = turn(step.wrapping_mul(k as u32).wrapping_neg());
        for x in cell.iter_mut() {
            *x = [x[0] * w[0] - x[1] * w[1], x[0] * w[1] + x[1] * w[0]];
        }
    }
    theta
}

#[cfg(test)]
mod tests;
