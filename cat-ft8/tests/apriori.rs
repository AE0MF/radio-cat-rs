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

//! A-priori decoding end to end: a hinted decode with no hints, no
//! settings, settings out of range or no kind enabled is the plain decode
//! bit for bit (list,
//! report and residual); with a QSO's hints or a call pair the host
//! presets recover a message the plain decode misses, report its kind, and
//! leave it unsubtracted.

mod common;

use std::ops::ControlFlow;

use cat_ft8::decode::apriori::{ApConfig, DecodeHints, Kind, C28_END, CQ_C28};
use cat_ft8::decode::{
    Band, BpFailure, CandidateScratch, Decode, DecodeConfig, DecodeList, PassEvent, PassesReport,
    HOST_DECODES,
};
use common::*;

/// Every field of a list entry, as bits.
fn fields(d: &Decode) -> (u128, u32, u32, u32, i32, u16, u8, u8, bool, Option<Kind>) {
    (
        d.payload.bits(),
        d.freq_hz.to_bits(),
        d.dt.to_bits(),
        d.snr_db.to_bits(),
        d.score(),
        d.candidate,
        d.hard_errors,
        d.rounds,
        d.tier2(),
        d.apriori(),
    )
}

type Run = (
    Vec<(u128, u32, u32, u32, i32, u16, u8, u8, bool, Option<Kind>)>,
    PassesReport,
    Vec<u32>,
);

fn go(_: PassEvent<'_>) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// The host presets' passes over `samples`: plain (`None`) or with hints
/// and settings.
fn run(samples: &[f32], hints: Option<(&DecodeHints<'_>, &ApConfig)>) -> Run {
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    let mut store = vec![Decode::EMPTY; HOST_DECODES];
    let mut list = DecodeList::new(&mut store);
    let mut audio = samples.to_vec();
    let mut scratch = Box::new(CandidateScratch::new());
    let report = match hints {
        None => dec.decode_passes(&mut audio, 0, &mut scratch, &mut list),
        Some((h, ap)) => {
            dec.decode_passes_hinted(&mut audio, 0, &mut scratch, &mut list, h, ap, go)
        }
    };
    (
        list.finish_payloads().iter().map(fields).collect(),
        report,
        audio.iter().map(|x| x.to_bits()).collect(),
    )
}

fn calls() -> (u32, u32) {
    (
        DecodeHints::call("K1ABC").unwrap(),
        DecodeHints::call("W9XYZ").unwrap(),
    )
}

#[test]
fn with_no_kind_that_can_run_it_is_the_plain_decode() {
    let (s, _) = qso_slot();
    let plain = run(&s, None);
    let (own, other) = calls();
    let pairs = [[own, other], [other, own]];
    let all = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let no_kind = DecodeHints { kinds: 0, ..all };
    let no_pairs = DecodeHints {
        kinds: Kind::Pair.bit(),
        pairs: &[],
        ..all
    };
    let mut no_rank = ApConfig::HOST;
    for r in &mut no_rank.rules {
        r.max_rank = 0;
    }
    // Settings out of range: no a-priori decoding at all.
    let out_of_range = ApConfig {
        scale: 0.0,
        ..ApConfig::HOST
    };
    assert!(out_of_range.check().is_err());
    let negative_margin = ApConfig {
        full_rival: Some(-1.0),
        ..ApConfig::HOST
    };
    // Calls beyond 28 bits (the QSO's calls with bit 28 set) are not
    // hints, though their low 28 bits are the QSO's.
    let wide_pairs = [[own + C28_END, other], [other, own | C28_END]];
    let wide = DecodeHints {
        kinds: DecodeHints::PARTY & !Kind::Cq.bit(),
        own: Some(own + C28_END),
        other: Some(other + 2 * C28_END),
        pairs: &wide_pairs,
    };
    let narrow = DecodeHints {
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
        ..wide
    };
    assert!(run(&s, Some((&narrow, &ApConfig::HOST))).0 != plain.0);
    for (name, h, ap) in [
        ("calls beyond 28 bits", &wide, &ApConfig::HOST),
        ("no kind", &no_kind, &ApConfig::HOST),
        ("the pair kind with no pairs", &no_pairs, &ApConfig::HOST),
        ("every rank limit 0", &all, &no_rank),
        ("a scale of 0", &all, &out_of_range),
        ("a negative rival margin", &all, &negative_margin),
    ] {
        let got = run(&s, Some((h, ap)));
        assert!(got.0 == plain.0, "{name}: list");
        assert_eq!(got.1, plain.1, "{name}: report");
        assert!(got.2 == plain.2, "{name}: residual");
    }
}

#[test]
fn hints_recover_the_message_and_leave_it_unsubtracted() {
    let (s, sent) = qso_slot();
    let plain = run(&s, None);
    assert_eq!(plain.0.len(), 1, "the plain decode has the CQ only");
    assert_eq!(plain.0[0].0, sent[1].bits());
    let (own, other) = calls();
    let filler = [
        DecodeHints::call("G4ABC").unwrap(),
        DecodeHints::call("JA1XYZ").unwrap(),
    ];
    let pairs = [filler, [other, own], [own, other], [CQ_C28, own]];
    let party = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let monitor = DecodeHints {
        kinds: DecodeHints::MONITOR,
        own: None,
        other: None,
        ..party
    };
    for (h, kind) in [(&party, Kind::Qso), (&monitor, Kind::Pair)] {
        let got = run(&s, Some((h, &ApConfig::HOST)));
        assert_eq!(got.0.len(), 2, "{}", kind.name());
        // The plain decode's entry first, as it was.
        assert!(got.0[0] == plain.0[0]);
        let ap = got.0[1];
        assert_eq!(ap.0, sent[0].bits());
        assert_eq!(ap.9, Some(kind));
        // Held as a tier-2 entry: subtracted only once confirmed.
        assert!(ap.8, "tier 2");
        // Not subtracted on its own evidence: the residual is the plain
        // decode's (the CQ subtracted alone).
        assert!(got.2 == plain.2);
    }
    // A pair list without the QSO's calls finds nothing more.
    let others = DecodeHints {
        pairs: &[filler],
        ..monitor
    };
    let got = run(&s, Some((&others, &ApConfig::HOST)));
    assert!(got.0 == plain.0 && got.2 == plain.2);
}

#[test]
fn a_whole_message_needs_the_qso_search_to_agree() {
    // The whole messages of K1ABC W9XYZ are RRR, RR73 and 73; the slot's
    // message is a report, so the whole-message kind alone (no QSO
    // search) must not turn it into one of them, and with both kinds the
    // QSO search's report wins.
    let (s, sent) = qso_slot();
    let (own, other) = calls();
    let full_only = DecodeHints {
        kinds: Kind::Full.bit(),
        own: Some(own),
        other: Some(other),
        pairs: &[],
    };
    let got = run(&s, Some((&full_only, &ApConfig::HOST)));
    assert!(got.0.iter().all(|d| d.9 != Some(Kind::Full)));
    let both = DecodeHints {
        kinds: Kind::Full.bit() | Kind::Qso.bit(),
        ..full_only
    };
    let got = run(&s, Some((&both, &ApConfig::HOST)));
    assert!(got
        .0
        .iter()
        .any(|d| d.0 == sent[0].bits() && d.9 == Some(Kind::Qso)));
}

#[test]
fn a_false_whole_message_is_refused_and_the_pair_kind_finds_the_report() {
    // `K1ABC W9XYZ +05`: the whole-message kind's best is one of RRR, RR73
    // or 73, within its limit (a false decode if accepted). The rival
    // check refuses it, and so does `FULL_MARGIN` alone (no rival check):
    // the QSO search, run for that guard although the QSO kind is not
    // enabled, finds the report. Either way the pair kind, tried after it,
    // decodes the report that was sent.
    let (s, sent) = report_slot();
    let (own, other) = calls();
    let pairs = [[own, other]];
    let h = DecodeHints {
        kinds: Kind::Full.bit() | Kind::Pair.bit(),
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    assert!(run(&s, None).0.iter().all(|d| d.0 != sent.bits()));
    let unchecked = ApConfig {
        full_rival: None,
        ..ApConfig::HOST
    };
    for ap in [&unchecked, &ApConfig::HOST] {
        let got = run(&s, Some((&h, ap)));
        assert_eq!(got.0.len(), 1, "{ap:?}");
        assert_eq!(got.0[0].0, sent.bits(), "{ap:?}");
        assert_eq!(got.0[0].9, Some(Kind::Pair), "{ap:?}");
    }
    // The whole-message kind alone, unchecked: nothing.
    let full_only = DecodeHints {
        kinds: Kind::Full.bit(),
        ..h
    };
    let got = run(&s, Some((&full_only, &unchecked)));
    assert!(got.0.iter().all(|d| d.9.is_none()), "{:?}", got.0);
}

#[test]
fn no_a_priori_decode_on_a_slot_cut_short_or_with_a_missing_start() {
    // The QSO's report, which the QSO's hints recover from the full slot,
    // is never an a-priori decode when its candidate has erased symbols:
    // the slot cut at 12 s (the last data symbols missing; with them in,
    // or without the rule, the hints recover it), or its first 1.5 s
    // missing.
    let (s, sent) = qso_slot();
    let (own, other) = calls();
    let pairs = [[own, other], [other, own]];
    let h = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let full = run(&s, Some((&h, &ApConfig::HOST)));
    assert!(full
        .0
        .iter()
        .any(|d| d.0 == sent[0].bits() && d.9.is_some()));
    let mut cut = s.clone();
    cut.truncate(144_000);
    let got = run(&cut, Some((&h, &ApConfig::HOST)));
    assert!(got.0 == run(&cut, None).0, "cut short");
    assert!(got.0.iter().all(|d| d.9.is_none()));
    // A missing start: `skip` samples not given.
    let skip = 18_000;
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    let mut store = vec![Decode::EMPTY; HOST_DECODES];
    let mut scratch = Box::new(CandidateScratch::new());
    let mut late = s.clone();
    late[..skip].fill(0.0);
    let mut plain_audio = late.clone();
    let mut list = DecodeList::new(&mut store);
    dec.decode_passes(&mut plain_audio, skip, &mut scratch, &mut list);
    let plain: Vec<u128> = list
        .finish_payloads()
        .iter()
        .map(|d| d.payload.bits())
        .collect();
    let mut list = DecodeList::new(&mut store);
    dec.decode_passes_hinted(
        &mut late,
        skip,
        &mut scratch,
        &mut list,
        &h,
        &ApConfig::HOST,
        go,
    );
    let got = list.finish_payloads();
    assert!(got.iter().all(|d| d.apriori().is_none()), "missing start");
    assert_eq!(
        got.iter().map(|d| d.payload.bits()).collect::<Vec<_>>(),
        plain
    );
}

#[test]
fn hinted_pass_one_fed_in_blocks_then_hinted_further_passes_equal_decode_passes_hinted() {
    // The streaming form: pass 1 fed as `i16` blocks and its candidates
    // decoded with `decode_candidate_hinted`, then
    // `decode_further_passes_hinted`, with the hints of a QSO (whose
    // report the hints recover) and of a whole message.
    let (own, other) = calls();
    let pairs = [[own, other], [other, own], [CQ_C28, own]];
    let party = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let full = DecodeHints {
        kinds: Kind::Full.bit(),
        ..party
    };
    for (slot, h) in [(qso_slot().0, &party), (whole_message_slot().0, &full)] {
        let pcm: Vec<i16> = slot
            .iter()
            .map(|&x| (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16)
            .collect();
        let audio: Vec<f32> = pcm.iter().map(|&x| f32::from(x) / 32_768.0).collect();
        for skip in [0, 12_000] {
            let mut want_audio = audio.clone();
            want_audio[..skip].fill(0.0);
            let mut w = Work::new(Band::DEFAULT);
            let mut dec = w.decoder(DecodeConfig::HOST);
            let mut store = vec![Decode::EMPTY; HOST_DECODES];
            let mut scratch = Box::new(CandidateScratch::new());
            let mut list = DecodeList::new(&mut store);
            let want_report = dec.decode_passes_hinted(
                &mut want_audio,
                skip,
                &mut scratch,
                &mut list,
                h,
                &ApConfig::HOST,
                go,
            );
            let want: Vec<_> = list.finish_payloads().iter().map(fields).collect();
            if skip == 0 {
                assert!(want.iter().any(|d| d.9.is_some()), "an a-priori decode");
            }
            let mut w = Work::new(Band::DEFAULT);
            let mut dec = w.decoder(DecodeConfig::HOST);
            let mut list = DecodeList::new(&mut store);
            dec.skip(skip);
            for block in pcm[skip..].chunks(1_000) {
                dec.feed_i16(block);
            }
            let kept = dec.find_candidates().kept;
            let mut crc = 0;
            for i in 0..kept {
                let r = dec
                    .decode_candidate_hinted(
                        i,
                        &mut scratch,
                        &audio,
                        skip,
                        h,
                        &ApConfig::HOST,
                        |_| {},
                    )
                    .unwrap();
                list.push(i, &r).unwrap();
                crc += usize::from(scratch.earlier_crc_failures());
            }
            list.count_earlier_crc_failures(crc);
            let mut residual = audio.clone();
            let report = dec.decode_further_passes_hinted(
                &mut residual,
                skip,
                &mut scratch,
                &mut list,
                h,
                &ApConfig::HOST,
                go,
            );
            let got: Vec<_> = list.finish_payloads().iter().map(fields).collect();
            assert!(got == want, "skip {skip}: list");
            assert_eq!(report, want_report, "skip {skip}: report");
            let bits = |a: &[f32]| a.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert!(
                bits(&residual[skip..]) == bits(&want_audio[skip..]),
                "skip {skip}: residual"
            );
        }
    }
}

#[test]
fn the_settings_can_be_written_out_in_full_with_any_features() {
    // A struct literal with every public field: the `profile` feature
    // must not add a field to `ApConfig` (its measurement modes are the
    // decoder configuration's).
    let ap = ApConfig {
        rules: ApConfig::HOST.rules,
        scale: 3.0,
        rounds: 30,
        top: 2,
        max_purity: 0.5,
        full_rival: Some(0.0),
    };
    assert_eq!(ap, ApConfig::HOST);
}

/// A slot with one signal at `snr_db` in white noise of `seed`.
fn one_signal(message: &str, snr_db: f64, seed: u64) -> (Vec<f32>, u128) {
    let (s, p) = slot(
        &[Signal {
            message,
            base_hz: 1_234.5,
            dt: 0.21,
            snr_db,
        }],
        seed,
    );
    (s, p[0].bits())
}

#[test]
fn the_own_call_kind_recovers_a_message_to_the_own_call() {
    // `K1ABC G4XYZ IO91` at −20 dB: the plain decode misses it; the own
    // call K1ABC in the first field recovers it; another own call, or the
    // kind disabled, does not.
    let (s, sent) = one_signal("K1ABC G4XYZ IO91", -20.0, 3);
    let plain = run(&s, None);
    assert!(plain.0.iter().all(|d| d.0 != sent));
    let (own, _) = calls();
    let h = DecodeHints {
        kinds: Kind::Own.bit(),
        own: Some(own),
        other: None,
        pairs: &[],
    };
    let got = run(&s, Some((&h, &ApConfig::HOST)));
    let d = got.0.iter().find(|d| d.0 == sent).expect("recovered");
    assert_eq!(d.9, Some(Kind::Own));
    assert!(d.8, "tier 2");
    assert!(got.2 == plain.2, "not subtracted");
    for h in [
        DecodeHints {
            own: DecodeHints::call("JA1XYZ"),
            ..h
        },
        DecodeHints {
            kinds: DecodeHints::PARTY & !Kind::Own.bit() & !Kind::Cq.bit(),
            ..h
        },
    ] {
        let got = run(&s, Some((&h, &ApConfig::HOST)));
        assert!(got.0 == plain.0 && got.2 == plain.2, "{h:?}");
    }
}

#[test]
fn the_cq_kind_recovers_a_cq() {
    // `CQ W9XYZ EN37` at −20.5 dB: the plain decode misses it; the CQ kind
    // recovers it with no calls given; with the kind disabled, nothing.
    let (s, sent) = one_signal("CQ W9XYZ EN37", -20.5, 1);
    let plain = run(&s, None);
    assert!(plain.0.iter().all(|d| d.0 != sent));
    let h = DecodeHints {
        kinds: Kind::Cq.bit(),
        ..DecodeHints::default()
    };
    let got = run(&s, Some((&h, &ApConfig::HOST)));
    let d = got.0.iter().find(|d| d.0 == sent).expect("recovered");
    assert_eq!((d.9, d.8), (Some(Kind::Cq), true));
    let off = DecodeHints {
        kinds: DecodeHints::PARTY & !Kind::Cq.bit(),
        own: DecodeHints::call("JA1XYZ"),
        ..h
    };
    let got = run(&s, Some((&off, &ApConfig::HOST)));
    assert!(got.0 == plain.0 && got.2 == plain.2);
}

#[test]
fn no_a_priori_decode_in_noise_or_an_empty_slot() {
    // Every kind enabled with a QSO's calls and pairs (CQ included): an
    // empty slot and slots of white noise give no decode at all, the
    // plain decode's result bit for bit.
    let (own, other) = calls();
    let pairs = [[own, other], [other, own], [CQ_C28, own], [CQ_C28, other]];
    let h = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let mut slots = vec![vec![0.0f32; cat_ft8::SLOT_SAMPLES]];
    for seed in 1..=12 {
        let mut s = vec![0.0f32; cat_ft8::SLOT_SAMPLES];
        add_noise(&mut s, NOISE_RMS, 0x6e6f_6973_6500 + seed);
        slots.push(s);
    }
    for (i, s) in slots.iter().enumerate() {
        let plain = run(s, None);
        let got = run(s, Some((&h, &ApConfig::HOST)));
        assert!(got.0.is_empty(), "slot {i}: {:?}", got.0);
        assert!(got.0 == plain.0 && got.2 == plain.2, "slot {i}");
    }
}

#[test]
fn the_counts_take_in_a_priori_decoding() {
    // Candidate by candidate (the split API), a-priori decoding adds its
    // hypotheses' belief-propagation rounds to `last_rounds`, and where it
    // turns a failed candidate into a decode the last attempt's CRC
    // failure, no longer the result, is counted as an earlier one. Over
    // the passes the CRC failures are then the plain decode's, and each
    // pass's rounds at least its.
    let (s, sent) = qso_slot();
    let (own, other) = calls();
    let pairs = [[own, other], [other, own]];
    let h = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let pcm: Vec<i16> = s
        .iter()
        .map(|&x| (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16)
        .collect();
    let audio: Vec<f32> = pcm.iter().map(|&x| f32::from(x) / 32_768.0).collect();
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    for block in pcm.chunks(1_000) {
        dec.feed_i16(block);
    }
    let kept = dec.find_candidates().kept;
    let mut plain_scratch = Box::new(CandidateScratch::new());
    let mut hinted_scratch = Box::new(CandidateScratch::new());
    let mut recovered = 0;
    let mut ran = 0;
    for i in 0..kept {
        let plain = dec
            .decode_candidate_with_audio(i, &mut plain_scratch, &audio, 0, |_| {})
            .unwrap();
        let hinted = dec
            .decode_candidate_hinted(
                i,
                &mut hinted_scratch,
                &audio,
                0,
                &h,
                &ApConfig::HOST,
                |_| {},
            )
            .unwrap();
        let (pr, pe) = (
            plain_scratch.last_rounds(),
            plain_scratch.earlier_crc_failures(),
        );
        let (hr, he) = (
            hinted_scratch.last_rounds(),
            hinted_scratch.earlier_crc_failures(),
        );
        match (&plain, &hinted) {
            (Err(failure), Ok(d)) => {
                assert!(d.apriori().is_some(), "{i}");
                assert!(d.payload.bits() == sent[0].bits(), "{i}");
                recovered += 1;
                assert!(hr > pr, "{i}: {hr} {pr}");
                assert_eq!(
                    he,
                    pe + u8::from(*failure == BpFailure::Crc),
                    "{i}: {failure:?}"
                );
            }
            _ => {
                assert_eq!(plain.map(|d| d.payload), hinted.map(|d| d.payload), "{i}");
                assert_eq!(he, pe, "{i}");
                assert!(hr >= pr, "{i}: {hr} {pr}");
                ran += usize::from(hr > pr);
            }
        }
    }
    assert_eq!(recovered, 1);
    assert!(
        ran > 0,
        "a-priori decoding ran on candidates it did not decode"
    );
    // Over the passes.
    let passes = |hints: Option<&DecodeHints<'_>>| {
        let mut w = Work::new(Band::DEFAULT);
        let mut dec = w.decoder(DecodeConfig::HOST);
        let mut store = vec![Decode::EMPTY; HOST_DECODES];
        let mut list = DecodeList::new(&mut store);
        let mut audio = s.clone();
        let mut scratch = Box::new(CandidateScratch::new());
        let mut rounds = Vec::new();
        let mut event = |e: PassEvent<'_>| {
            if let PassEvent::Done(p) = e {
                rounds.push(p.bp_rounds);
            }
            ControlFlow::Continue(())
        };
        let report = match hints {
            None => dec.decode_passes_staged(&mut audio, 0, &mut scratch, &mut list, &mut event),
            Some(h) => dec.decode_passes_hinted(
                &mut audio,
                0,
                &mut scratch,
                &mut list,
                h,
                &ApConfig::HOST,
                &mut event,
            ),
        };
        (report, rounds)
    };
    let (plain, plain_rounds) = passes(None);
    let (hinted, hinted_rounds) = passes(Some(&h));
    assert_eq!(hinted.report.crc_failed, plain.report.crc_failed);
    assert_eq!(hinted.report.decoded, plain.report.decoded + 1);
    assert_eq!(plain_rounds.len(), hinted_rounds.len());
    assert!(plain_rounds.iter().zip(&hinted_rounds).all(|(p, h)| h >= p));
    assert!(hinted_rounds[0] > plain_rounds[0]);
}
