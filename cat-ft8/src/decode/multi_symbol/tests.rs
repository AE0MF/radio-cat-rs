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

extern crate std;

use std::boxed::Box;
use std::vec;
use std::vec::Vec;

use super::*;
use crate::decode::frontend::INPUT_LIMIT;
use crate::decode::sync::{dt_of, ROW_SECONDS};
use crate::decode::testutil::{add_noise, add_signal, empty_slot, symbols_of, Noise};
use crate::symbols::{data_index, DATA_SYMBOLS};

const TAU: f64 = 2.0 * core::f64::consts::PI;

/// A clean signal's base frequency and start offset (s), and its first
/// sample: the nominal 0.5 s plus 0.1 s.
const F0: f32 = 1_234.5;
const DT: f32 = 0.1;
const T0: i32 = 7_200;

fn slot_with(message: &str, f0: f32) -> (Vec<f32>, [u8; SYMBOL_COUNT]) {
    let symbols = symbols_of(message);
    let mut slot = empty_slot();
    add_signal(&mut slot, &symbols, f0, DT, 0.5);
    (slot, symbols)
}

fn power(c: [f32; 2]) -> f32 {
    c[0] * c[0] + c[1] * c[1]
}

/// Zeroed tone values on the heap.
fn cells() -> Box<Cells> {
    Box::new([[[0.0; 2]; 8]; SYMBOL_COUNT])
}

#[test]
fn tones_mark_the_frame() {
    let mut costas = 0;
    for (k, &m) in TONES.iter().enumerate() {
        if data_index(k).is_some() {
            assert_eq!(m, 0xff, "symbol {k}");
        } else {
            let (a, i) = (k / 36, k % 36);
            assert_eq!(
                (COSTAS_POSITIONS[a], m),
                (k - i, 1 << COSTAS[i]),
                "symbol {k}"
            );
            costas += 1;
        }
    }
    assert_eq!(costas + DATA_SYMBOLS, SYMBOL_COUNT);
}

#[test]
fn tone_twiddles_are_the_tones_turns() {
    for (j, w) in TONE_TWIDDLES.iter().enumerate() {
        for (t, (&wc, &ws)) in w[0].iter().zip(&w[1]).enumerate() {
            let turns = (t as f64 - 3.5) * (j as f64 + 0.5) / PER_SYMBOL as f64;
            let (c, s) = (libm::cos(TAU * turns), -libm::sin(TAU * turns));
            assert!(
                (f64::from(wc) - c).abs() < 1e-6 && (f64::from(ws) - s).abs() < 1e-6,
                "j {j} t {t}"
            );
        }
    }
}

#[test]
fn droop_undoes_the_triangles_gain() {
    // The triangle (weights 60 − |m|, 119 taps) at f from its centre:
    // (sin(πf/200) / (60 sin(πf/12 000)))², within 2 × 10⁻⁵ of sinc²(f /
    // 200 Hz). The inner entries undo it to 1.2 × 10⁻⁵; the outer pair is
    // the transcription error the table's doc names.
    for (t, &d) in DROOP.iter().enumerate() {
        let f = (t as f64 - 3.5) * f64::from(TONE_SPACING_HZ);
        let x = core::f64::consts::PI * f / 200.0;
        let sinc2 = (libm::sin(x) / x) * (libm::sin(x) / x);
        let y = core::f64::consts::PI * f / f64::from(SAMPLE_RATE);
        let gain = (libm::sin(x) / (60.0 * libm::sin(y))) * (libm::sin(x) / (60.0 * libm::sin(y)));
        assert!((gain / sinc2 - 1.0).abs() < 2e-5, "t {t}");
        if t == 0 || t == 7 {
            assert_eq!(d, 1.040_45, "t {t}");
            assert!((1.0 / gain - 1.040_292).abs() < 1e-6, "t {t}");
        } else {
            assert!((f64::from(d) * gain - 1.0).abs() < 1.2e-5, "t {t}");
        }
    }
}

#[test]
fn start_sample_is_the_start_a_decode_reports() {
    for row in [-26i16, 0, 5, 17, 36] {
        for frac in [-0.5f32, -0.25, 0.0, 0.3, 0.5] {
            let dt = dt_of(i32::from(row)) + frac * ROW_SECONDS;
            let want = libm::round(f64::from(NOMINAL_START_S + dt) * f64::from(SAMPLE_RATE));
            assert!(
                (f64::from(start_sample(row, frac)) - want).abs() <= 1.0,
                "row {row} frac {frac}"
            );
        }
    }
    assert_eq!(start_sample(NOMINAL_START_ROW as i16, 0.0), 6_000);
    assert_eq!(start_sample(NOMINAL_START_ROW as i16 + 1, 0.5), 7_440);
}

#[test]
fn a_clean_signal_has_its_tones_and_costas_arrays() {
    let (slot, symbols) = slot_with("CQ K1ABC FN42", F0);
    let mut cells = cells();
    assert_eq!(tone_values(&slot, 0, T0, F0, &mut cells), 0);
    let mut top = 0.0f32;
    for (k, &sent) in symbols.iter().enumerate() {
        if data_index(k).is_none() {
            continue;
        }
        let p: Vec<f32> = cells[k].iter().map(|&c| power(c)).collect();
        let best = (0..8).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap();
        assert_eq!(best, usize::from(sent), "symbol {k}");
        // The other tones at least 20 dB below (the waveform's smoothed
        // transitions leak a little into the neighbouring tones).
        for (t, &pt) in p.iter().enumerate() {
            assert!(t == best || pt < 1e-2 * p[best], "symbol {k} tone {t}");
        }
        top = top.max(p[best]);
    }
    // Every Costas symbol's known tone holds the signal at the data's
    // level (the triangle's droop undone), the first and last a little
    // lower (the waveform's ramps at its ends).
    for (k, &sent) in symbols.iter().enumerate() {
        if data_index(k).is_some() {
            continue;
        }
        assert_eq!(TONES[k], 1 << sent, "symbol {k}");
        let p = power(cells[k][usize::from(sent)]) / top;
        let low = if k == 0 || k == SYMBOL_COUNT - 1 {
            0.85
        } else {
            0.95
        };
        assert!(p > low && p <= 1.01, "Costas symbol {k}: {p}");
    }
}

/// Tone t of the symbol from `start`, directly in `f64`: the triangle's
/// 119 taps around each of the 32 centres, the mixing by tone 3.5's
/// frequency from `t0`, the 32-point sum and the droop.
fn direct(audio: &[f32], skip: usize, t0: i32, f0: f32, start: i32, t: usize) -> [f64; 2] {
    let fc = f64::from(f0) + 3.5 * f64::from(TONE_SPACING_HZ);
    let (mut re, mut im) = (0.0, 0.0);
    for j in 0..PER_SYMBOL {
        let centre = start + (DECIMATION * j + DECIMATION / 2) as i32;
        let (mut vr, mut vi) = (0.0, 0.0);
        for m in -59..=59i32 {
            let n = centre + m;
            if n < skip as i32 || n >= audio.len() as i32 {
                continue;
            }
            let x = f64::from(audio[n as usize]) * f64::from(60 - m.abs());
            let a = -TAU * fc * f64::from(n - t0) / f64::from(SAMPLE_RATE);
            vr += x * libm::cos(a);
            vi += x * libm::sin(a);
        }
        let b = -TAU * (t as f64 - 3.5) * (j as f64 + 0.5) / PER_SYMBOL as f64;
        let (c, s) = (libm::cos(b), libm::sin(b));
        re += vr * c - vi * s;
        im += vr * s + vi * c;
    }
    let d = f64::from(DROOP[t]);
    [re * d, im * d]
}

#[test]
fn tone_values_match_a_direct_sum_with_missing_audio() {
    // Noise with a signal; the start missing (skip) and the end cut short,
    // so that the first and last symbols are erased and their neighbours
    // partly read zeros. The missing start holds junk (huge, non-finite):
    // it must not be read.
    let (mut slot, _) = slot_with("K1ABC W9XYZ -11", F0);
    add_noise(&mut slot, 0.05, 3);
    let skip = T0 as usize + 3 * SAMPLES_PER_SYMBOL + 500;
    let end = T0 as usize + 70 * SAMPLES_PER_SYMBOL + 1_000;
    let mut clean = slot.clone();
    for (i, x) in slot[..skip].iter_mut().enumerate() {
        *x = [1e20, f32::NAN, -3.0, f32::INFINITY][i % 4];
    }
    clean[..skip].fill(0.0);
    let (audio, clean) = (&slot[..end], &clean[..end]);
    let mut cells = cells();
    let erased = tone_values(audio, skip, T0, F0, &mut cells);
    let mut want_erased = 0u128;
    let mut scale = 0.0f64;
    let mut worst = 0.0f64;
    for k in 0..SYMBOL_COUNT {
        let start = T0 + (SAMPLES_PER_SYMBOL * k) as i32;
        let centre = start + (SAMPLES_PER_SYMBOL / 2) as i32;
        let out = centre < skip as i32 || centre >= audio.len() as i32;
        want_erased |= u128::from(out) << k;
        for t in 0..8 {
            let got = [f64::from(cells[k][t][0]), f64::from(cells[k][t][1])];
            if out {
                assert_eq!(got, [0.0, 0.0], "symbol {k} tone {t}");
                continue;
            }
            let want = direct(clean, skip, T0, F0, start, t);
            scale = scale.max(libm::hypot(want[0], want[1]));
            worst = worst.max(libm::hypot(got[0] - want[0], got[1] - want[1]));
        }
    }
    assert_eq!(erased, want_erased);
    assert_eq!(erased.count_ones(), 3 + 8);
    // The mixer's phases are entries of one turn (each within 1/1 920 of
    // a turn below the exact phase): an error below a hundredth of the
    // largest value.
    assert!(worst < 1e-2 * scale, "{worst} against {scale}");
}

#[test]
fn samples_out_of_range_read_as_the_front_end_reads_them() {
    // A signal in noise, then single samples replaced across the frame:
    // the values are those of the audio the front end's cleanup gives
    // (0 for a non-finite sample, ±2¹⁶ beyond it), bit for bit, through
    // both the whole blocks and the blocks at the audio's ends.
    let (mut slot, _) = slot_with("K1ABC W9XYZ -11", F0);
    add_noise(&mut slot, 0.05, 9);
    let end = T0 as usize + 75 * SAMPLES_PER_SYMBOL + 17;
    let skip = T0 as usize + 100;
    let bad = [
        (f32::NAN, 0.0),
        (f32::INFINITY, 0.0),
        (f32::NEG_INFINITY, 0.0),
        (1e20, INPUT_LIMIT),
        (-1e30, -INPUT_LIMIT),
        (70_000.0, INPUT_LIMIT),
    ];
    for (n, &(x, as_read)) in bad.iter().enumerate() {
        let mut audio = slot[..end].to_vec();
        let mut cleaned = audio.clone();
        for at in [
            skip + 3,
            T0 as usize + 30 * SAMPLES_PER_SYMBOL + 7 * n,
            end - 2,
        ] {
            audio[at] = x;
            cleaned[at] = as_read;
        }
        let (mut got, mut want) = (cells(), cells());
        let e1 = tone_values(&audio, skip, T0, F0, &mut got);
        let e2 = tone_values(&cleaned, skip, T0, F0, &mut want);
        assert_eq!(e1, e2);
        let bits =
            |c: &Cells| -> Vec<u32> { c.iter().flatten().flatten().map(|v| v.to_bits()).collect() };
        assert_eq!(bits(&got), bits(&want), "sample {x}");
    }
}

#[test]
fn the_frequency_error_is_measured_and_taken_out() {
    // A signal 0.4 Hz above the frequency the values are taken at: each
    // symbol advances 0.4 × 0.16 = 0.064 turn more.
    let (slot, symbols) = slot_with("CQ DX K1ABC FN42", F0 + 0.4);
    let mut cells = cells();
    let erased = tone_values(&slot, 0, T0, F0, &mut cells);
    let theta = correct_frequency(&mut cells, erased);
    assert!((theta - 0.064).abs() < 0.002, "{theta}");
    // Corrected: none left.
    let mut again = cells.clone();
    let rest = correct_frequency(&mut again, erased);
    assert!(rest.abs() < 0.002, "{rest}");
    // Consecutive Costas symbols then advance half a turn.
    let (a, b) = (
        cells[0][usize::from(symbols[0])],
        cells[1][usize::from(symbols[1])],
    );
    let advance = atan2_turns(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
    assert!((advance.abs() - 0.5).abs() < 0.01, "{advance}");
}

#[test]
fn nothing_to_measure_leaves_the_values() {
    let mut cells = Box::new([[[0.5; 2]; 8]; SYMBOL_COUNT]);
    let all = (1u128 << SYMBOL_COUNT) - 1;
    assert_eq!(correct_frequency(&mut cells, all), 0.0);
    assert!(cells.iter().flatten().all(|&c| c == [0.5, 0.5]));
    let mut zero = Box::new([[[0.0; 2]; 8]; SYMBOL_COUNT]);
    assert_eq!(correct_frequency(&mut zero, 0), 0.0);
    // No audio: every symbol erased.
    let mut cells = Box::new([[[0.5; 2]; 8]; SYMBOL_COUNT]);
    let erased = tone_values(&vec![0.0; 100], 0, T0, F0, &mut cells);
    assert_eq!(erased.count_ones() as usize, SYMBOL_COUNT);
    assert!(cells.iter().flatten().all(|&c| c == [0.0, 0.0]));
    // A skip past the end of the audio: the same, not a panic.
    let mut cells = Box::new([[[0.5; 2]; 8]; SYMBOL_COUNT]);
    let erased = tone_values(&[0.0; 1000], 2000, T0, F0, &mut cells);
    assert_eq!(erased.count_ones() as usize, SYMBOL_COUNT);
    assert!(cells.iter().flatten().all(|&c| c == [0.0, 0.0]));
}

/// Bit `i`'s value as the codeword of `symbols` holds it.
fn codeword_bit(symbols: &[u8; SYMBOL_COUNT], i: usize) -> bool {
    let k = (0..SYMBOL_COUNT)
        .find(|&k| data_index(k) == Some(i / 3))
        .unwrap();
    let value = crate::symbols::GRAY_UNMAP[usize::from(symbols[k])];
    (value >> (2 - i % 3)) & 1 == 1
}

#[test]
fn a_clean_signals_soft_bits_are_its_codeword() {
    let (slot, symbols) = slot_with("K1ABC W9XYZ RR73", F0);
    let mut cells = cells();
    let erased = tone_values(&slot, 0, T0, F0, &mut cells);
    correct_frequency(&mut cells, erased);
    let mut llr = [0.0f32; N];
    soft_bits(&cells, erased, 4.0, &mut llr);
    for (i, &l) in llr.iter().enumerate() {
        assert_eq!(l < 0.0, codeword_bit(&symbols, i), "bit {i}");
    }
    let mean = llr.iter().map(|l| l.abs()).sum::<f32>() / N as f32;
    assert!((mean - 4.0).abs() < 1e-4, "{mean}");
}

/// The soft bits written out: every block hypothesis of every data
/// symbol, the same products and sums in the same order.
fn soft_bits_by_hypothesis(cells: &Cells, erased: u128, target: f32) -> [f32; N] {
    let held = |k: usize| -> Vec<[f32; 2]> {
        let mut v: Vec<[f32; 2]> = (0..8)
            .filter(|&t| erased >> k & 1 == 0 && TONES[k] >> t & 1 == 1)
            .map(|t| cells[k][t])
            .collect();
        if v.is_empty() {
            v.push([0.0, 0.0]);
        }
        v
    };
    let mut llr = [0.0f32; N];
    let (mut sum, mut live) = (0.0f32, 0usize);
    for (k, row) in cells.iter().enumerate() {
        let Some(d) = data_index(k) else { continue };
        if erased >> k & 1 == 1 {
            continue;
        }
        live += 3;
        let mut metric = [0.0f32; 8];
        for (t, m) in metric.iter_mut().enumerate() {
            let x = row[t];
            for l in held(k - 1) {
                for r in held(k + 1) {
                    let (sr, si) = ((l[0] - x[0]) + r[0], (l[1] - x[1]) + r[1]);
                    *m = m.max(sr * sr + si * si);
                }
            }
        }
        for (j, bit) in llr[3 * d..3 * d + 3].iter_mut().enumerate() {
            let one = |t: usize| (crate::symbols::GRAY_UNMAP[t] >> (2 - j)) & 1 == 1;
            let top = |want: bool| {
                (0..8)
                    .filter(|&t| one(t) == want)
                    .map(|t| metric[t])
                    .fold(f32::MIN, f32::max)
            };
            *bit = top(false) - top(true);
            sum += bit.abs();
        }
    }
    let scale = target * live as f32 / sum;
    llr.map(|x| x * scale)
}

#[test]
fn soft_bits_take_every_block_hypothesis() {
    let mut r = Noise(5);
    for trial in 0..20 {
        let mut cells = cells();
        for c in cells.iter_mut().flatten() {
            *c = [r.gauss() as f32, r.gauss() as f32];
        }
        // Erasures at the ends, and in the middle of a data run.
        let mut erased = 0u128;
        for k in 0..SYMBOL_COUNT {
            let edge = k < trial % 9 || k + trial % 7 >= SYMBOL_COUNT;
            if edge || (trial % 3 == 0 && (20..23).contains(&k)) {
                erased |= 1 << k;
                cells[k] = [[0.0; 2]; 8];
            }
        }
        let mut llr = [1.0f32; N];
        soft_bits(&cells, erased, 3.0, &mut llr);
        let want = soft_bits_by_hypothesis(&cells, erased, 3.0);
        assert_eq!(
            llr.map(f32::to_bits),
            want.map(f32::to_bits),
            "trial {trial}"
        );
        // Erased symbols' bits are 0; the others' mean magnitude is the
        // target.
        let mut live = Vec::new();
        for k in 0..SYMBOL_COUNT {
            let Some(d) = data_index(k) else { continue };
            if erased >> k & 1 == 1 {
                assert_eq!(llr[3 * d..3 * d + 3], [0.0; 3], "trial {trial}");
            } else {
                live.extend_from_slice(&llr[3 * d..3 * d + 3]);
            }
        }
        let mean = live.iter().map(|l| l.abs()).sum::<f32>() / live.len() as f32;
        assert!((mean - 3.0).abs() < 1e-4, "trial {trial}: {mean}");
    }
}
