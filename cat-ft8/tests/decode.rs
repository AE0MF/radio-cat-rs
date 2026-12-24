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

//! End-to-end decoder tests on synthetic slots made with this crate's
//! encoder and seeded `libm` noise (no external decoder): pinned
//! decode-rate floors and golden output hashes for both configurations,
//! overlapping, early, late and partial signals, input that starts late,
//! workspace reuse, call-table repeatability, and the SNR estimate on a
//! steep passband and beside a strong neighbour.
//!
//! The golden hashes cover every output field's bits, the text and the
//! report; they must match on every platform (the determinism promise).
//! The bulk false-decode run is in `decode_bulk.rs`.

mod common;

use cat_ft8::decode::{Band, DecodeConfig, Decoder, SubtractConfig, HOST_DECODES, SMALL_DECODES};
use cat_ft8::message::{CallHashes, CallTable, NoHashes, Payload};
use cat_ft8::SLOT_SAMPLES;
use common::*;

/// The rate floors' configurations, both on the default band (the small
/// setup's own band and capacity are covered by the golden entry): the
/// presets (100 candidates on the host, 75 with min-sum) and the same
/// rules with the full 200-candidate buffer, so the larger setting keeps
/// its floors as well as its golden hashes.
const CONFIGS: [(&str, DecodeConfig); 4] = [
    ("HOST", DecodeConfig::HOST),
    ("min-sum on the default band", DecodeConfig::SMALL),
    (
        "HOST, 200 candidates",
        DecodeConfig::HOST.with_candidates(200),
    ),
    (
        "min-sum on the default band, 200 candidates",
        DecodeConfig::SMALL.with_candidates(200),
    ),
];

/// (SNR dB, slots, minimum decodes for each of [`CONFIGS`]): the counts
/// measured when the floors were pinned (2026-10-26), raised when the
/// presets took the second attempt (2026-11-10). Results are
/// deterministic, so a lower count is a regression; raise a floor when a
/// change improves it.
const FLOORS: [(f64, usize, [usize; 4]); 3] = [
    (-19.5, 20, [9, 7, 9, 7]),
    (-18.5, 20, [18, 17, 18, 17]),
    (-17.0, 20, [20, 20, 20, 20]),
];

#[test]
fn decode_rates_meet_their_pinned_floors() {
    for (snr, n, floors) in FLOORS {
        let slots: Vec<_> = (0..n)
            .map(|i| random_slot(snr, 50_000 + i as u64 + (snr * -100.0) as u64))
            .collect();
        for ((name, config), floor) in CONFIGS.iter().zip(floors) {
            let results = par_map(n, |i| {
                let out = decode(&slots[i].0, *config);
                let hit = out.decodes.iter().any(|d| d.payload == slots[i].1);
                (hit, out.decodes.len() - usize::from(hit))
            });
            let decoded = results.iter().filter(|r| r.0).count();
            let false_decodes: usize = results.iter().map(|r| r.1).sum();
            println!("{name} SNR {snr}: {decoded}/{n} decoded, {false_decodes} false");
            assert_eq!(false_decodes, 0, "{name} SNR {snr}");
            assert!(
                decoded >= floor,
                "{name} SNR {snr}: {decoded} < floor {floor}"
            );
        }
    }
}

/// The golden slots: a busy slot (weak, strong, overlapping, early and
/// late signals, band edges), carriers in noise, and the busy slot cut at
/// 13.5 s.
fn golden_slots() -> (Vec<Vec<f32>>, Vec<Payload>) {
    let busy = [
        Signal {
            message: "CQ K1ABC FN42",
            base_hz: 600.0,
            dt: 0.0,
            snr_db: -19.0,
        },
        Signal {
            message: "K1ABC W9XYZ -11",
            base_hz: 1_000.3,
            dt: 0.37,
            snr_db: -15.0,
        },
        Signal {
            message: "W9XYZ K1ABC R-09",
            base_hz: 1_500.0,
            dt: 0.1,
            snr_db: -8.0,
        },
        Signal {
            message: "CQ DX G4ABC IO91",
            base_hz: 1_520.0,
            dt: 0.6,
            snr_db: -8.0,
        },
        Signal {
            message: "G4ABC JA1XYZ PM95",
            base_hz: 2_200.7,
            dt: -0.2,
            snr_db: 0.0,
        },
        Signal {
            message: "TNX BOB 73 GL",
            base_hz: 2_600.0,
            dt: -1.7,
            snr_db: -10.0,
        },
        Signal {
            message: "CQ VK2ABC QF56",
            base_hz: 300.0,
            dt: 1.9,
            snr_db: -10.0,
        },
        Signal {
            message: "PA0ABC/P DL1XYZ JO62",
            base_hz: 3_090.0,
            dt: 0.2,
            snr_db: -6.0,
        },
    ];
    let (busy, sent) = slot(&busy, 1);
    let mut carriers = vec![0.0f32; SLOT_SAMPLES];
    for (f, a) in [(777.7, 0.05), (1_900.0, 0.02), (2_450.3, 0.1)] {
        for (n, x) in carriers.iter_mut().enumerate() {
            *x += (a * libm::cos(2.0 * core::f64::consts::PI * f * n as f64 / 12_000.0)) as f32;
        }
    }
    add_noise(&mut carriers, NOISE_RMS, 2);
    let partial = busy[..27 * SLOT_SAMPLES / 30].to_vec();
    (vec![busy, carriers, partial], sent)
}

/// A decoder setup: name, band, configuration and decode capacity.
type Setup = (&'static str, Band, DecodeConfig, usize);

/// The golden setups. The first three pin the decoder with the full
/// 200-candidate buffer: the host configuration; min-sum on the default
/// band (the host buffers with the small configuration's rule); and the
/// real small setup (200–2900 Hz, min-sum, 64 decodes). The last three pin
/// the same setups at the presets' defaults (100 candidates on the host,
/// 75 with min-sum), which decode the same messages here; their hashes
/// differ because the report counts (candidates kept and dropped) do.
const SETUPS: [Setup; 6] = [
    (
        "HOST, 200 candidates",
        Band::DEFAULT,
        DecodeConfig::HOST.with_candidates(200),
        HOST_DECODES,
    ),
    (
        "min-sum on the default band, 200 candidates",
        Band::DEFAULT,
        DecodeConfig::SMALL.with_candidates(200),
        HOST_DECODES,
    ),
    (
        "small setup, 200 candidates",
        Band::SMALL,
        DecodeConfig::SMALL.with_candidates(200),
        SMALL_DECODES,
    ),
    ("HOST", Band::DEFAULT, DecodeConfig::HOST, HOST_DECODES),
    (
        "min-sum on the default band",
        Band::DEFAULT,
        DecodeConfig::SMALL,
        HOST_DECODES,
    ),
    (
        "small setup",
        Band::SMALL,
        DecodeConfig::SMALL,
        SMALL_DECODES,
    ),
];

/// Decodes in each golden slot (busy, carriers, cut) for each setup, all of
/// them transmitted. The small band excludes the signal at 3 090 Hz.
/// (Before the presets took the second attempt, min-sum missed the −19 dB
/// signal: 7 and 6.)
const GOLDEN_COUNTS: [[usize; 3]; 6] = [
    [8, 0, 8],
    [8, 0, 8],
    [7, 0, 7],
    [8, 0, 8],
    [8, 0, 8],
    [7, 0, 7],
];

/// Golden hashes of the decode output of [`golden_slots`] for each setup:
/// the first three pinned 2026-10-26/27, the last three for the presets'
/// default candidate counts 2026-10-27; all six re-pinned when the presets
/// took the second attempt and OSD-1's second tier (2026-11-10: min-sum
/// decodes the −19 dB signal, and every setup's report counts change).
const GOLDEN: [u64; 6] = [
    0x0edf_658b_3660_00db,
    0x13c9_1f28_707a_0fbf,
    0x626e_e7b8_1a5f_f6cf,
    0x41dc_a064_e9ab_0bdd,
    0x608a_d3b7_10b0_9de9,
    0x4029_a1ec_a8d8_7101,
];

#[test]
fn golden_decode_hashes() {
    let (slots, sent) = golden_slots();
    for (((name, band, config, capacity), want), counts) in
        SETUPS.into_iter().zip(GOLDEN).zip(GOLDEN_COUNTS)
    {
        let outs = par_map(slots.len(), |i| {
            decode_setup(&slots[i], band, config, capacity)
        });
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for out in &outs {
            hash_output(&mut hash, out);
        }
        for (i, out) in outs.iter().enumerate() {
            println!("{name} slot {i}: {:?} {:?}", out.texts, out.report);
        }
        // Feed blocks do not matter: the busy slot in 1 013-sample blocks.
        let mut w = Work::new(band);
        let mut dec = w.decoder(config);
        for block in slots[0].chunks(1_013) {
            dec.feed(block);
        }
        assert_eq!(
            run_into(&mut dec, &mut NoHashes, capacity),
            outs[0],
            "{name}"
        );
        // Only transmitted messages decode, exactly as many as when the
        // hashes were pinned, and none in the carrier slot.
        for (i, out) in outs.iter().enumerate() {
            for d in &out.decodes {
                assert!(
                    sent.contains(&d.payload),
                    "{name} slot {i}: false decode {d:?}"
                );
            }
        }
        let got = [
            outs[0].decodes.len(),
            outs[1].decodes.len(),
            outs[2].decodes.len(),
        ];
        println!(
            "{name}: decodes per golden slot {got:?} of {} sent",
            sent.len()
        );
        assert_eq!(got, counts, "{name}");
        // The carriers reach belief propagation and converge on the
        // all-zero word, which is rejected rather than reported.
        assert!(outs[1].report.all_zero_rejected > 0, "{name}");
        assert_eq!(hash, want, "{name}: golden decode hash {hash:#018x}");
    }
}

#[test]
fn overlapping_signals_10_to_30_hz_apart() {
    for df in [10.0, 20.0, 30.0] {
        for ddt in [0.0, 0.5] {
            // Equal strength: both decode.
            let (s, p) = slot(
                &[
                    Signal {
                        message: "CQ K1ABC FN42",
                        base_hz: 1_200.0,
                        dt: 0.1,
                        snr_db: -8.0,
                    },
                    Signal {
                        message: "K1ABC W9XYZ -11",
                        base_hz: 1_200.0 + df,
                        dt: 0.1 + ddt,
                        snr_db: -8.0,
                    },
                ],
                7,
            );
            let out = decode(&s, DecodeConfig::HOST);
            assert_eq!(out.decodes.len(), 2, "{df} Hz, {ddt} s: {:?}", out.texts);
            assert!(p
                .iter()
                .all(|q| out.decodes.iter().any(|d| d.payload == *q)));
            // 12 dB apart: the strong one decodes and nothing false appears
            // (the weak one needs subtraction, a later pass).
            let (s, p) = slot(
                &[
                    Signal {
                        message: "CQ K1ABC FN42",
                        base_hz: 1_200.0,
                        dt: 0.1,
                        snr_db: 0.0,
                    },
                    Signal {
                        message: "K1ABC W9XYZ -11",
                        base_hz: 1_200.0 + df,
                        dt: 0.1 + ddt,
                        snr_db: -12.0,
                    },
                ],
                7,
            );
            let out = decode(&s, DecodeConfig::HOST);
            assert!(
                out.decodes.iter().any(|d| d.payload == p[0]),
                "{df} Hz, {ddt} s"
            );
            assert!(
                out.decodes.iter().all(|d| p.contains(&d.payload)),
                "{df} Hz, {ddt} s"
            );
        }
    }
}

#[test]
fn early_late_and_band_edge_signals_decode() {
    let cases = [
        (-2.4, 1_000.0),
        (-1.6, 1_000.0),
        (1.6, 1_000.0),
        (2.4, 1_000.0),
        (0.0, 101.0),
        (0.0, 3_099.0),
    ];
    let results = par_map(cases.len(), |i| {
        let (dt, f) = cases[i];
        let (s, p) = slot(
            &[Signal {
                message: "CQ K1ABC FN42",
                base_hz: f,
                dt,
                snr_db: -12.0,
            }],
            3,
        );
        let out = decode(&s, DecodeConfig::HOST);
        (
            out.decodes.iter().find(|d| d.payload == p[0]).copied(),
            out.decodes.len(),
        )
    });
    for ((dt, f), (d, n)) in cases.iter().zip(results) {
        let d = d.unwrap_or_else(|| panic!("dt {dt}, {f} Hz: not decoded"));
        assert_eq!(n, 1);
        assert!((f64::from(d.dt) - dt).abs() <= 0.03, "{d:?}");
        assert!((f64::from(d.freq_hz) - f).abs() <= 1.0, "{d:?}");
    }
}

#[test]
fn partial_input_decodes_before_the_slot_ends() {
    // A signal at the nominal start ends at about 13.1 s.
    let (s, p) = slot(
        &[Signal {
            message: "K1ABC W9XYZ RR73",
            base_hz: 1_444.0,
            dt: 0.0,
            snr_db: -12.0,
        }],
        9,
    );
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    let cut = 13 * 12_000 + 6_000;
    for block in s[..cut].chunks(1_920) {
        dec.feed(block);
    }
    let early = run(&mut dec, &mut NoHashes);
    assert!(early.report.rows_filled < 184);
    assert_eq!(
        early.decodes.iter().map(|d| d.payload).collect::<Vec<_>>(),
        p
    );
    // Feeding the rest and decoding again gives the whole-slot result.
    dec.feed(&s[cut..]);
    let full = run(&mut dec, &mut NoHashes);
    assert_eq!(full, decode(&s, DecodeConfig::HOST));
    assert_eq!(full.report.rows_filled, 184);
}

#[test]
fn input_that_starts_late_still_decodes() {
    // The first second is missing: the signal's first 0.5 s (three
    // symbols) are lost.
    let (s, p) = slot(
        &[Signal {
            message: "CQ DX G4ABC IO91",
            base_hz: 900.0,
            dt: 0.0,
            snr_db: -10.0,
        }],
        4,
    );
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    assert_eq!(dec.skip(12_000), 12_000);
    dec.feed(&s[12_000..]);
    let out = run(&mut dec, &mut NoHashes);
    assert_eq!(out.report.skipped_samples, 12_000);
    assert!(
        out.decodes.iter().any(|d| d.payload == p[0]),
        "{:?}",
        out.texts
    );
}

#[test]
fn workspaces_are_reusable_and_may_alternate() {
    let slots: Vec<Vec<f32>> = (0..4).map(|i| random_slot(-14.0, 700 + i).0).collect();
    let fresh: Vec<Output> = slots
        .iter()
        .map(|s| decode(s, DecodeConfig::HOST))
        .collect();
    let (mut a, mut b) = (Work::new(Band::DEFAULT), Work::new(Band::DEFAULT));
    let (mut da, mut db) = (a.decoder(DecodeConfig::HOST), b.decoder(DecodeConfig::HOST));
    for (i, s) in slots.iter().enumerate() {
        let dec: &mut Decoder<'_> = if i % 2 == 0 { &mut da } else { &mut db };
        dec.start_slot();
        for block in s.chunks(4_000) {
            dec.feed(block);
        }
        assert_eq!(run(dec, &mut NoHashes), fresh[i], "slot {i}");
    }
}

#[test]
fn a_seeded_call_table_gives_repeatable_text() {
    let (s, _) = slot(
        &[
            Signal {
                message: "<PJ4/K1ABC> W9XYZ",
                base_hz: 800.0,
                dt: 0.1,
                snr_db: -6.0,
            },
            Signal {
                message: "W9XYZ <PJ4/K1ABC> -11",
                base_hz: 1_700.0,
                dt: 0.3,
                snr_db: -6.0,
            },
        ],
        12,
    );
    let seeded = || {
        let mut t: CallTable<16> = CallTable::new();
        t.remember("PJ4/K1ABC");
        t
    };
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    dec.feed(&s);
    let first = run(&mut dec, &mut seeded());
    let second = run(&mut dec, &mut seeded());
    let unseeded = run(&mut dec, &mut NoHashes);
    assert_eq!(first, second);
    assert_eq!(first.texts.len(), 2);
    assert!(
        first.texts.iter().all(|t| t.contains("PJ4/K1ABC")),
        "{:?}",
        first.texts
    );
    assert_ne!(first.texts, unseeded.texts);
}

/// Windowed-sinc band-pass taps (Blackman window), −6 dB at `lo` and `hi`.
fn band_pass(lo: f64, hi: f64, taps: usize) -> Vec<f64> {
    let m = (taps - 1) as f64;
    let pi = core::f64::consts::PI;
    (0..taps)
        .map(|n| {
            let k = n as f64 - m / 2.0;
            let sinc = |f: f64| {
                if k == 0.0 {
                    2.0 * f / 12_000.0
                } else {
                    libm::sin(2.0 * pi * f * k / 12_000.0) / (pi * k)
                }
            };
            let w = 0.42 - 0.5 * libm::cos(2.0 * pi * n as f64 / m)
                + 0.08 * libm::cos(4.0 * pi * n as f64 / m);
            (sinc(hi) - sinc(lo)) * w
        })
        .collect()
}

/// Power gain of `taps` at `f` Hz.
fn gain2(taps: &[f64], f: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, &h) in taps.iter().enumerate() {
        let a = 2.0 * core::f64::consts::PI * f * n as f64 / 12_000.0;
        re += h * libm::cos(a);
        im -= h * libm::sin(a);
    }
    re * re + im * im
}

#[test]
fn snr_on_a_steep_passband() {
    // Noise through a 600–1 600 Hz band-pass (−6 dB at the edges, −43 dB
    // 100 Hz outside them, over 100 dB at 2 kHz) above a white floor 45 dB
    // down. Every signal is 10 dB below the noise density at its own
    // centre frequency.
    let taps = band_pass(600.0, 1_600.0, 255);
    assert!(10.0 * libm::log10(gain2(&taps, 2_000.0)) < -44.0);
    let floor = libm::pow(10.0, -45.0 / 20.0);
    let mut white = vec![0.0f64; SLOT_SAMPLES + taps.len()];
    let mut r = Rng(100);
    for x in white.iter_mut() {
        *x = NOISE_RMS * r.gauss();
    }
    let mut s: Vec<f32> = (0..SLOT_SAMPLES)
        .map(|i| {
            taps.iter()
                .enumerate()
                .map(|(k, &h)| h * white[i + taps.len() - 1 - k])
                .sum::<f64>() as f32
        })
        .collect();
    add_noise(&mut s, NOISE_RMS * floor, 900);
    // (base Hz, message, allowed error dB): within the passband, and with
    // the signal on an edge, where the noise changes by tens of dB across
    // the reference.
    let signals = [
        (900.0, "K1ABC W9XYZ -11", 1.5),
        (1_250.0, "W9XYZ K1ABC R-09", 1.5),
        (650.0, "CQ K1ABC FN42", 3.5),
        (1_500.0, "CQ DX G4ABC IO91", 3.5),
        (1_560.0, "G4ABC JA1XYZ PM95", 3.5),
    ];
    let mut payloads = Vec::new();
    for (f, m, _) in signals {
        let local = gain2(&taps, f + 21.875) + floor * floor;
        let amp = amplitude(-10.0, NOISE_RMS * libm::sqrt(local));
        payloads.push(add_with_amplitude(
            &mut s,
            &Signal {
                message: m,
                base_hz: f,
                dt: 0.2,
                snr_db: 0.0,
            },
            amp,
        ));
    }
    let out = decode(&s, DecodeConfig::HOST);
    for ((f, _, tol), p) in signals.iter().zip(payloads) {
        let d = out
            .decodes
            .iter()
            .find(|d| d.payload == p)
            .unwrap_or_else(|| panic!("{f} Hz not decoded"));
        println!("{f} Hz: {:.1} dB", d.snr_db);
        assert!((d.snr_db + 10.0).abs() <= *tol as f32, "{f} Hz: {d:?}");
    }
}

#[test]
fn snr_beside_a_strong_neighbour() {
    // A signal 10 dB below the noise with one 10 dB stronger 60–75 Hz
    // above or below (inside one side's noise reference, not over the
    // signal). The low quantile keeps most of the neighbour out; when the
    // neighbour lies wholly inside one side's reference the estimate reads
    // up to about 2.5 dB low.
    for (i, offset) in [60.0, -60.0, 75.0, -75.0].into_iter().enumerate() {
        let (s, p) = slot(
            &[
                Signal {
                    message: "CQ K1ABC FN42",
                    base_hz: 1_300.0,
                    dt: 0.2,
                    snr_db: -10.0,
                },
                Signal {
                    message: "K1ABC W9XYZ -11",
                    base_hz: 1_300.0 + offset,
                    dt: 0.5,
                    snr_db: 0.0,
                },
            ],
            30 + i as u64,
        );
        let out = decode(&s, DecodeConfig::HOST);
        let d = out
            .decodes
            .iter()
            .find(|d| d.payload == p[0])
            .unwrap_or_else(|| panic!("{offset}"));
        println!("neighbour at {offset:+} Hz: {:.1} dB", d.snr_db);
        assert!((d.snr_db + 10.0).abs() <= 2.5, "{offset}: {d:?}");
    }
}

/// Multi-pass setups: fixed ones (every setting spelled out, so their pins
/// do not move with a preset) — two and three passes on the host settings
/// with one-symbol segments and 100 later candidates, two passes with
/// min-sum on the small band (the API allows it; the `SMALL` preset stays
/// at one pass) — and the `HOST` preset as adopted.
fn multi_pass_setups() -> [Setup; 4] {
    let sub = SubtractConfig::DEFAULT;
    let host = DecodeConfig::HOST
        .with_candidates(100)
        .with_later_candidates(100)
        .with_subtract(sub);
    [
        (
            "HOST, 2 passes",
            Band::DEFAULT,
            host.with_passes(2),
            HOST_DECODES,
        ),
        (
            "HOST, 3 passes",
            Band::DEFAULT,
            host.with_passes(3),
            HOST_DECODES,
        ),
        (
            "small setup, 2 passes",
            Band::SMALL,
            DecodeConfig::SMALL
                .with_candidates(75)
                .with_later_candidates(75)
                .with_subtract(sub)
                .with_passes(2),
            SMALL_DECODES,
        ),
        ("HOST", Band::DEFAULT, DecodeConfig::HOST, HOST_DECODES),
    ]
}

/// The multi-pass golden slots: the single-pass golden slots, a crowded
/// slot of 30 messages and the same cut at 13.5 s, and the crowded slot
/// with its first second missing.
fn multi_pass_slots() -> Vec<(Vec<f32>, usize, Vec<Payload>)> {
    let (golden, sent) = golden_slots();
    let mut out: Vec<(Vec<f32>, usize, Vec<Payload>)> =
        golden.into_iter().map(|s| (s, 0, sent.clone())).collect();
    let (crowd, crowd_sent) = crowded_slot(30, 21);
    out.push((crowd.clone(), 0, crowd_sent.clone()));
    out.push((crowd[..162_000].to_vec(), 0, crowd_sent.clone()));
    let mut late = crowd;
    late[..12_000].fill(0.0);
    out.push((late, 12_000, crowd_sent));
    out
}

/// Golden hashes of the multi-pass output (decodes, texts, the slot's
/// report and the residual's bits) of [`multi_pass_slots`] for each of
/// [`multi_pass_setups`], and the decodes per slot (pinned 2026-10-28;
/// re-pinned the same day when the report's search and rejection counts
/// became totals over the passes — with the earlier report rebuilt from
/// the pass reports the earlier pins still hold, so decodes, texts and
/// residuals are unchanged; re-pinned when the subtraction's reference
/// took its sine and cosine from a polynomial and its sums in lanes: the
/// decodes per slot are unchanged, the residuals' bits are not; re-pinned
/// when the presets took the second attempt and OSD-1's second tier,
/// 2026-11-10: min-sum decodes the −19 dB signal of the first and third
/// slots, and the reports change; re-pinned when the host preset took
/// order 2 and the multi-symbol attempt, 2026-11-11: the host setups
/// decode one more message of the crowded slot whole and with its start
/// missing, the small setup is unchanged; re-pinned when the subtraction's
/// drift estimate unwrapped the groups' errors and fell back to no drift
/// on a poor fit: the same decodes in every slot, the residuals' bits
/// differ, and one later-pass decode of the crowded slot in two setups
/// moves by under 0.01 Hz and 0.01 dB).
const MULTI_GOLDEN: [u64; 4] = [
    0xf188_0be8_9914_6b39,
    0x6b43_d7a9_c601_0a7d,
    0xa31f_52d7_c6ed_22e7,
    0x69e4_0946_cfec_8fae,
];
const MULTI_COUNTS: [[usize; 6]; 4] = [
    [8, 0, 8, 27, 26, 27],
    [8, 0, 8, 29, 28, 29],
    [7, 0, 7, 26, 26, 25],
    [8, 0, 8, 29, 28, 29],
];

#[test]
fn multi_pass_golden_hashes() {
    let slots = multi_pass_slots();
    let mut got_hashes = Vec::new();
    let mut got_counts = Vec::new();
    for (name, band, config, capacity) in multi_pass_setups() {
        let outs = par_map(slots.len(), |i| {
            let (s, skip, _) = &slots[i];
            decode_passes_setup(s, *skip, band, config, capacity)
        });
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for (out, residual) in &outs {
            hash_output(&mut hash, out);
            for x in residual {
                fnv1a(&mut hash, &x.to_bits().to_le_bytes());
            }
        }
        // Only transmitted messages, each once.
        for (i, (out, _)) in outs.iter().enumerate() {
            let mut p: Vec<u128> = out.decodes.iter().map(|d| d.payload.bits()).collect();
            for d in &out.decodes {
                assert!(
                    slots[i].2.contains(&d.payload),
                    "{name} slot {i}: false decode"
                );
            }
            p.sort_unstable();
            p.dedup();
            assert_eq!(
                p.len(),
                out.decodes.len(),
                "{name} slot {i}: a payload twice"
            );
        }
        let counts: Vec<usize> = outs.iter().map(|o| o.0.decodes.len()).collect();
        println!("{name}: decodes per slot {counts:?}, hash {hash:#018x}");
        got_hashes.push(hash);
        got_counts.push(counts);
    }
    assert_eq!(got_counts, MULTI_COUNTS.map(|c| c.to_vec()).to_vec());
    assert_eq!(got_hashes, MULTI_GOLDEN.to_vec(), "{got_hashes:#018x?}");
}

/// The split API driving the passes by hand — candidates decoded with
/// the pass's audio on several threads in any order, merged in order (with their first
/// attempts' CRC failures), each pass's subtractions
/// (`DecodeList::to_subtract`) made in that order on one thread — gives
/// exactly what `decode_passes` gives: decodes, the slot's report (search
/// counts summed over passes, input counters from pass 1, the list's
/// counts) and the residual, with and without a missing start. The last
/// slot has a pass-1 decode of OSD-1's second tier, not subtracted before
/// pass 2, which confirms it, so it is subtracted before pass 3, after
/// pass 2's own decodes: checked pass by pass with and without the
/// missing start. Order 2 and the multi-symbol attempt run only with the
/// audio, which the latter reads (the residual after the first pass):
/// checked on the crowded slot.
#[test]
fn passes_by_hand_on_threads_match_decode_passes() {
    use cat_ft8::decode::{
        subtract, CandidateResult, CandidateScratch, Decode, DecodeList, MultiSymbolConfig,
        Order2Config, OsdConfig, SUBTRACT_SCRATCH_BYTES,
    };
    let (crowd, _) = crowded_slot(30, 22);
    let standard = standard_slot(20, 63, -22.0, 8.0);
    let tier2 = (
        "HOST, second attempt and tier 2",
        Band::DEFAULT,
        DecodeConfig::HOST
            .with_retry(10)
            .with_osd(Some(OsdConfig::new(10, 21).with_tier2(31))),
        HOST_DECODES,
    );
    let multi_symbol = (
        "HOST, order 2 and the multi-symbol attempt",
        Band::DEFAULT,
        DecodeConfig::HOST
            .with_multi_symbol(Some(MultiSymbolConfig::new(0, 28)))
            .with_order2(Some(Order2Config::new(32, 28))),
        HOST_DECODES,
    );
    let cases = multi_pass_setups()
        .into_iter()
        .chain([multi_symbol])
        .map(|setup| (&crowd, setup))
        .chain([(&standard, tier2)]);
    for (input, (name, band, config, capacity)) in cases {
        for skip in [0, 12_000] {
            let mut slot = input.clone();
            slot[..skip].fill(0.0);
            let (want, want_residual) = decode_passes_setup(&slot, skip, band, config, capacity);
            for threads in [1, 3, 8] {
                let mut w = Work::new(band);
                let mut dec = w.decoder(config);
                let mut store = vec![Decode::EMPTY; capacity];
                let mut list = DecodeList::new(&mut store);
                let mut audio = slot.clone();
                let mut sub_scratch = vec![0u8; SUBTRACT_SCRATCH_BYTES];
                let mut first_report = None;
                let mut search = [0usize; 3];
                // By pass: the payloads of the tier-2 decodes listed, of
                // the earlier entries confirmed, and of the subtractions
                // made before the pass.
                let mut listed: Vec<(u8, u128)> = Vec::new();
                let mut confirmed: Vec<(u8, u128)> = Vec::new();
                let mut subtracted: Vec<(u8, Vec<u128>)> = Vec::new();
                for pass in 1..=config.passes {
                    if pass > 1 {
                        let due: Vec<Decode> = list.to_subtract().copied().collect();
                        if due.is_empty() || list.len() == capacity {
                            break;
                        }
                        subtracted.push((pass, due.iter().map(|d| d.payload.bits()).collect()));
                        for d in &due {
                            subtract(&mut audio, d, skip, &config.subtract, &mut sub_scratch)
                                .unwrap();
                        }
                        list.next_pass();
                    }
                    let tiers: Vec<bool> =
                        list.finish_payloads().iter().map(|d| d.tier2()).collect();
                    dec.start_slot();
                    dec.skip(skip);
                    dec.feed(&audio[skip..]);
                    let sync = if pass == 1 {
                        dec.find_candidates()
                    } else {
                        dec.find_later_candidates()
                    };
                    search[0] += sync.found;
                    search[1] += sync.kept;
                    search[2] += sync.dropped;
                    let kept = sync.kept;
                    let d = &dec;
                    let pass_audio = &audio;
                    let mut results: Vec<(usize, CandidateResult, usize)> =
                        std::thread::scope(|s| {
                            let hs: Vec<_> = (0..threads)
                                .map(|t| {
                                    s.spawn(move || {
                                        let mut scratch = Box::new(CandidateScratch::new());
                                        (t..kept)
                                            .step_by(threads)
                                            .rev()
                                            .map(|i| {
                                                let r = d
                                                    .decode_candidate_with_audio(
                                                        i,
                                                        &mut scratch,
                                                        pass_audio,
                                                        skip,
                                                        |_| {},
                                                    )
                                                    .unwrap();
                                                (i, r, usize::from(scratch.earlier_crc_failures()))
                                            })
                                            .collect::<Vec<_>>()
                                    })
                                })
                                .collect();
                            hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
                        });
                    results.sort_by_key(|r| r.0);
                    let crc: usize = results.iter().map(|r| r.2).sum();
                    let ordered: Vec<CandidateResult> = results.into_iter().map(|r| r.1).collect();
                    listed.extend(ordered.iter().filter_map(|r| match r {
                        Ok(d) if d.tier2() => Some((pass, d.payload.bits())),
                        _ => None,
                    }));
                    list.merge(&ordered).unwrap();
                    list.count_earlier_crc_failures(crc);
                    let now = list.finish_payloads();
                    confirmed.extend(
                        tiers
                            .iter()
                            .zip(now)
                            .filter(|(&t, e)| t && !e.tier2())
                            .map(|(_, e)| (pass, e.payload.bits())),
                    );
                    if pass == 1 {
                        first_report = Some(dec.report(&list));
                    }
                }
                // The list's counts over the slot, the searches summed, the
                // input counters pass 1's.
                let first = first_report.unwrap();
                let mut report = dec.report(&list);
                [
                    report.candidates_found,
                    report.candidates_kept,
                    report.candidates_dropped,
                ] = search;
                report.rows_filled = first.rows_filled;
                report.sanitised_samples = first.sanitised_samples;
                report.clamped_samples = first.clamped_samples;
                report.skipped_samples = first.skipped_samples;
                report.floored_levels = first.floored_levels;
                report.top_levels = first.top_levels;
                let at = format!("{name}, skip {skip}, {threads} threads");
                assert_eq!(list.finish_payloads(), &want.decodes[..], "{at}");
                assert_eq!(report, want.report, "{at}");
                assert!(
                    audio
                        .iter()
                        .zip(&want_residual)
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{at}"
                );
                if name == tier2.0 {
                    // One tier-2 decode, listed in pass 1 and not subtracted
                    // before pass 2; pass 2 confirms it, and it is
                    // subtracted before pass 3, after pass 2's own decodes.
                    let [(1, p)] = listed[..] else {
                        panic!("{at}: tier 2 listed {listed:x?}")
                    };
                    assert_eq!(confirmed, [(2, p)], "{at}");
                    let passes: Vec<u8> = subtracted.iter().map(|s| s.0).collect();
                    assert_eq!(passes, [2, 3], "{at}");
                    assert!(!subtracted[0].1.contains(&p), "{at}");
                    let third = &subtracted[1].1;
                    assert_eq!(third.last(), Some(&p), "{at}");
                    assert_eq!(third.iter().filter(|&&q| q == p).count(), 1, "{at}");
                }
            }
        }
    }
}
