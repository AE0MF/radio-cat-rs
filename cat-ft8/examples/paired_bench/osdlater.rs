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

//! `osdlater CONFIG OUTFILE PREFIX FROM TO`: the empty-slot count of the
//! false decodes the OSD of the attempts after the first can make, for
//! the false-decode bound of the second attempt's OSD (N1's stage) and of
//! order 2 and the multi-symbol attempt (N2's stages) together.
//!
//! The `empty` set's blocks `PREFIX` followed by FROM..TO (four digits)
//! are decoded with CONFIG with its OSD off (so belief propagation's own
//! decodes and every pass are as without OSD), and each pass again with
//! that many passes. In each pass, every candidate of rank below
//! CONFIG's OSD candidates that no attempt decodes is counted (M, the OSD
//! runs) and its codewords taken as CONFIG's decoder would take them, in
//! its order: order 2's pair over the second attempt's soft bits (where
//! CONFIG has order 2, its second tier to order 2's limit), then OSD-1's
//! codeword over the same soft bits (its second tier to OSD's), then,
//! where CONFIG has the multi-symbol attempt and the candidate's sync
//! score is at least its minimum, OSD-1's codeword over the
//! multi-symbol soft bits (its second tier to that attempt's limit). The
//! first that is a decode (not zero, CRC, unpacking with no hashes,
//! within the first tier or a plain standard message within the second)
//! and not a payload the pass already listed is a false decode (F); the
//! second attempt's OSD-1 alone is counted apart (F₁, N1's stage). One
//! JSON object to OUTFILE: the counts, F by stage and by Hamming
//! distance, and one line per false decode.
//!
//! `osdlater sum N FILE…`: the files' totals and the bound of the rate
//! per slot, U95(F) · N / M, for F and for F₁, with N the OSD runs per
//! slot of a crowded slot (`osd_runs` per `crowded` record of a `run`).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

use cat_ft8::crc;
use cat_ft8::decode::multi_symbol::{candidate_soft_bits, start_sample};
use cat_ft8::decode::osd::{order1, order2, OsdScratch};
use cat_ft8::decode::soft::soft_bits_amplitude_at;
use cat_ft8::decode::sync::refine;
use cat_ft8::decode::{
    Candidate, CandidateScratch, Decode, DecodeConfig, DecodeList, Decoder, FrontEnd, BIN_HZ,
    CANDIDATES,
};
use cat_ft8::ldpc::N;
use cat_ft8::message::{unpack, NoHashes, Payload};
use serde_json::{json, Value};

use crate::common::par_map;
use crate::sets::build;
use crate::{parse_config, provenance, Setup};

/// The stages a false decode is counted under, in the decoder's order.
const STAGES: [&str; 3] = ["order2", "order1", "multi_symbol"];

/// Hamming distances counted (0..=40).
const DH: usize = 41;

/// The counts.
#[derive(Clone)]
struct Cal {
    slots: u64,
    /// OSD runs: candidates counted (M).
    runs: u64,
    /// Belief propagation's CRC failures and decodes (the decode with OSD
    /// off, every pass).
    bp_crc: u64,
    bp_decodes: u64,
    /// False decodes by stage ([`STAGES`]), and by Hamming distance.
    by_stage: [u64; 3],
    by_distance: [u64; DH],
    /// The second attempt's OSD-1 alone (F₁).
    first_round: u64,
    /// One line per false decode.
    events: String,
}

impl Cal {
    fn new() -> Self {
        Cal {
            slots: 0,
            runs: 0,
            bp_crc: 0,
            bp_decodes: 0,
            by_stage: [0; 3],
            by_distance: [0; DH],
            first_round: 0,
            events: String::new(),
        }
    }

    fn merge(&mut self, o: &Cal) {
        self.slots += o.slots;
        self.runs += o.runs;
        self.bp_crc += o.bp_crc;
        self.bp_decodes += o.bp_decodes;
        for (a, b) in self.by_stage.iter_mut().zip(o.by_stage) {
            *a += b;
        }
        for (a, b) in self.by_distance.iter_mut().zip(o.by_distance) {
            *a += b;
        }
        self.first_round += o.first_round;
        self.events.push_str(&o.events);
    }
}

/// A codeword's payload if it is a decode within the first tier `t1` or,
/// as a plain standard message, within the second `t2`.
fn decode_of(a91: u128, distance: u32, t1: u8, t2: u8) -> Option<Payload> {
    if a91 == 0 || !crc::check(a91) {
        return None;
    }
    let p = Payload::from_bits(a91 >> 14)?;
    unpack(&p, &mut NoHashes).ok()?;
    let ok = distance <= u32::from(t1) || (distance <= u32::from(t2) && p.is_plain_standard());
    ok.then_some(p)
}

/// The decode of a failed candidate `i` of `dec`'s last pass, as
/// `config`'s OSD would take it, leaving out payloads in `listed`: the
/// stage ([`STAGES`] index), the distance and the payload, and whether
/// the second attempt's OSD-1 alone makes a decode.
fn later_decode(
    dec: &Decoder<'_>,
    i: usize,
    audio: &[f32],
    skip: usize,
    config: &DecodeConfig,
    listed: &[u128],
    osd: &mut OsdScratch,
) -> (Option<(usize, u32, Payload)>, bool) {
    let Some(o) = config.osd else {
        return (None, false);
    };
    let c: Candidate = dec.candidates()[i];
    let spec = dec.spectrogram();
    let (frac_row, frac_bin) = refine(spec, &c);
    let target = config.llr_scale;
    let new = |p: &Payload| !listed.contains(&p.bits());
    let mut llr = [0.0f32; N];
    soft_bits_amplitude_at(spec, &c, frac_row, frac_bin, target, &mut llr);
    let rows = config.order2.map_or(0, |o2| usize::from(o2.rows));
    let (one, pair) = order2(&llr, osd, rows);
    let mut taken = Vec::new();
    if let (Some(p), Some(o2)) = (pair, config.order2) {
        taken.push((
            0,
            p.distance,
            decode_of(p.a91, p.distance, o.max_distance, o2.tier2_max_distance),
        ));
    }
    let first = decode_of(one.a91, one.distance, o.max_distance, o.tier2_max_distance);
    taken.push((1, one.distance, first));
    if let Some(m) = config.multi_symbol.filter(|m| c.score >= m.min_score) {
        let f0 = (spec.band().first_bin() + usize::from(c.base)) as f32 + frac_bin;
        let t0 = start_sample(c.start_row, frac_row);
        candidate_soft_bits(audio, skip, t0, f0 * BIN_HZ, target, &mut llr);
        let best = order1(&llr, osd);
        let d = decode_of(
            best.a91,
            best.distance,
            o.max_distance,
            m.tier2_max_distance,
        );
        taken.push((2, best.distance, d));
    }
    let hit = taken
        .into_iter()
        .find_map(|(stage, distance, p)| p.filter(new).map(|p| (stage, distance, p)));
    (hit, first.is_some_and(|p| new(&p)))
}

/// Counts one slot of `samples` (the first `skip` missing) with `setup`;
/// `label` names it in the event lines.
fn count_slot(cal: &mut Cal, samples: &[f32], skip: usize, setup: &Setup, label: &str) {
    cal.slots += 1;
    let band = setup.band;
    let mut front = Box::new(FrontEnd::new());
    let mut levels = vec![0u8; band.spectrogram_len()];
    let mut sync_buf = vec![0.0f32; Decoder::sync_scratch_len(band)];
    let mut scratch = Box::new(CandidateScratch::new());
    let mut osd = Box::new(OsdScratch::new());
    let mut store = vec![Decode::EMPTY; setup.decodes];
    // The later attempts run only on candidates below both OSD's limit and
    // the retry rank.
    let limit = setup
        .config
        .osd
        .map_or(0, |o| usize::from(o.candidates))
        .min(usize::from(setup.config.retry));
    let full = setup.config.with_osd(None);
    let mut cands = vec![Candidate::default(); CANDIDATES.max(full.candidate_capacity())];
    // The full decode first, for its passes and its decodes; then each
    // pass again as the last (the full decode's last is itself).
    let mut pass = full.passes;
    let mut first_decode = true;
    loop {
        let mut dec = Decoder::new(
            &mut front,
            &mut levels,
            &mut sync_buf,
            &mut cands,
            band,
            full.with_passes(pass),
        )
        .expect("the bench's buffers fit");
        let mut list = DecodeList::new(&mut store);
        let mut audio = vec![0.0f32; skip];
        audio.extend_from_slice(samples);
        let rep = dec.decode_passes(&mut audio, skip, &mut scratch, &mut list);
        if first_decode {
            cal.bp_crc += rep.report.crc_failed as u64;
            cal.bp_decodes += list.len() as u64;
            pass = rep.passes_run;
            first_decode = false;
        }
        let listed: Vec<u128> = list
            .finish_payloads()
            .iter()
            .map(|d| d.payload.bits())
            .collect();
        for i in 0..dec.candidates().len().min(limit) {
            let failed = matches!(
                dec.decode_candidate_with_audio(i, &mut scratch, &audio, skip, |_| {}),
                Some(Err(_))
            );
            if !failed {
                continue;
            }
            cal.runs += 1;
            let (hit, first_round) =
                later_decode(&dec, i, &audio, skip, &setup.config, &listed, &mut osd);
            cal.first_round += u64::from(first_round);
            if let Some((stage, distance, p)) = hit {
                cal.by_stage[stage] += 1;
                cal.by_distance[(distance as usize).min(DH - 1)] += 1;
                let _ = writeln!(
                    cal.events,
                    "{label},{pass},{i},{},{distance},{:020x},{:?},{}",
                    STAGES[stage],
                    p.bits(),
                    p.message_type(),
                    dec.candidates()[i].score
                );
            }
        }
        if pass <= 1 {
            break;
        }
        pass -= 1;
    }
}

/// The exact one-sided 95% upper bound of a Poisson mean with `k` counted.
fn u95(k: u64) -> f64 {
    let cdf = |m: f64| {
        let (mut term, mut sum) = ((-m).exp(), 0.0);
        for i in 0..=k {
            if i > 0 {
                term *= m / i as f64;
            }
            sum += term;
        }
        sum
    };
    let (mut lo, mut hi) = (0.0f64, 200.0f64);
    for _ in 0..200 {
        let m = 0.5 * (lo + hi);
        if cdf(m) > 0.05 {
            lo = m;
        } else {
            hi = m;
        }
    }
    hi
}

pub fn osd_later(
    cfg: &str,
    out: &Path,
    prefix: &str,
    from: usize,
    to: usize,
) -> Result<(), String> {
    let setup = parse_config(cfg)?;
    if setup.config.osd.is_none() {
        return Err("osdlater: CONFIG needs OSD".into());
    }
    let blocks: Vec<String> = (from..=to).map(|b| format!("{prefix}{b:04}")).collect();
    let per = crate::sets::set_size("empty").ok_or("no empty set")?;
    let total = blocks.len() * per;
    let t = Instant::now();
    let chunks = 512.min(total);
    let parts = par_map(chunks, |c| {
        let mut cal = Cal::new();
        for i in (c..total).step_by(chunks) {
            let (block, index) = (&blocks[i / per], i % per);
            let slot = build("empty", block, index);
            count_slot(
                &mut cal,
                &slot.samples,
                slot.skip,
                &setup,
                &format!("{block},{index}"),
            );
        }
        cal
    });
    let mut cal = Cal::new();
    for p in &parts {
        cal.merge(p);
    }
    let f: u64 = cal.by_stage.iter().sum();
    let v = json!({"config": cfg, "prefix": prefix, "from": from, "to": to,
        "slots": cal.slots, "runs": cal.runs, "bp_crc": cal.bp_crc, "bp_decodes": cal.bp_decodes,
        "false_decodes": f, "first_round": cal.first_round,
        "by_stage": STAGES.iter().zip(cal.by_stage).map(|(s, n)| json!([s, n])).collect::<Vec<_>>(),
        "by_distance": cal.by_distance.to_vec(), "events": cal.events,
        "provenance": provenance(), "seconds": t.elapsed().as_secs_f64()});
    fs::write(out, v.to_string()).map_err(|e| e.to_string())?;
    eprintln!(
        "{cfg} {prefix}{from:04}-{to:04}: {} slots in {:.0} s; OSD runs {}; false decodes {f} (second attempt's OSD-1 alone {})",
        cal.slots,
        t.elapsed().as_secs_f64(),
        cal.runs,
        cal.first_round
    );
    Ok(())
}

pub fn osd_later_sum(n: f64, files: &[&str]) -> Result<(), String> {
    let (mut slots, mut runs, mut f, mut f1) = (0u64, 0u64, 0u64, 0u64);
    let mut by_stage = [0u64; 3];
    let mut by_distance = [0u64; DH];
    for file in files {
        let v: Value =
            serde_json::from_str(&fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?)
                .map_err(|e| format!("{file}: {e}"))?;
        let u = |k: &str| v[k].as_u64().ok_or(format!("{file}: no {k}"));
        slots += u("slots")?;
        runs += u("runs")?;
        f += u("false_decodes")?;
        f1 += u("first_round")?;
        for (i, s) in by_stage.iter_mut().enumerate() {
            *s += v["by_stage"][i][1].as_u64().unwrap_or(0);
        }
        for (i, d) in by_distance.iter_mut().enumerate() {
            *d += v["by_distance"][i].as_u64().unwrap_or(0);
        }
    }
    let bound = |k: u64| u95(k) * n / runs.max(1) as f64;
    println!(
        "files {} slots {slots} OSD runs M {runs} N {n}",
        files.len()
    );
    println!(
        "false decodes F {f} (order 2 {}, OSD-1 {}, multi-symbol {}): bound {:.3e} per slot",
        by_stage[0],
        by_stage[1],
        by_stage[2],
        bound(f)
    );
    println!(
        "second attempt's OSD-1 alone F1 {f1}: bound {:.3e} per slot",
        bound(f1)
    );
    let dh: Vec<String> = by_distance
        .iter()
        .enumerate()
        .filter(|(_, &c)| c > 0)
        .map(|(d, c)| format!("{d}: {c}"))
        .collect();
    println!("by distance: {}", dh.join(", "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Poisson bound's known values.
    #[test]
    fn u95_matches_the_table() {
        for (k, want) in [(0, 2.996), (1, 4.744), (2, 6.296), (24, 33.75)] {
            assert!((u95(k) - want).abs() < 0.01, "{k}: {}", u95(k));
        }
    }

    /// On weak signals (`sweep` slots at −21 to −20.5 dB, one per stage),
    /// every decode the counter takes for a failed candidate of pass 1 is
    /// one the decoder itself lists with its OSD on: the counter takes
    /// codewords as the decoder does, at each stage.
    #[test]
    fn the_counter_takes_what_the_decoder_decodes() {
        let setup = parse_config("host,passes=1,osd2=32:28,msd=3000:28").unwrap();
        let mut stages = Vec::new();
        for index in [2_014, 3_092, 3_554] {
            let slot = build("sweep", "main", index);
            let mut cal = Cal::new();
            count_slot(&mut cal, &slot.samples, slot.skip, &setup, "t");
            assert!(cal.runs <= 10 && cal.slots == 1);
            let d = crate::record::decode_input(&slot.samples, slot.skip, &slot.sent, &setup);
            for line in cal.events.lines() {
                let f: Vec<&str> = line.split(',').collect();
                let payload = u128::from_str_radix(f[5], 16).unwrap();
                assert!(
                    d.decodes.iter().any(|x| x.payload == payload),
                    "slot {index}: {line}"
                );
                stages.push(f[3].to_string());
            }
        }
        stages.sort();
        assert_eq!(stages, ["multi_symbol", "order1", "order2"]);
    }
}
