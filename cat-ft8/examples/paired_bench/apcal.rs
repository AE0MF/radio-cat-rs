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

//! `apcal CONFIG OUTFILE PREFIX FROM TO`: the
//! empty-slot count of a-priori decoding's false decodes, kind by kind.
//!
//! The `empty` set's blocks are decoded with CONFIG without hints (as the
//! decoder does), each pass again as the last, as `osdlater` does. In
//! each pass every candidate of rank below the a-priori rank that no
//! attempt decodes is counted (M), and every hypothesis of every kind
//! CONFIG enables is tried on it with the slot's hints (the bench's
//! `for_slot` with nothing sent: random own and other calls and a list of
//! random pairs), whatever the kind's limit. Every admissible codeword a
//! hypothesis gives (CRC, fixed bits kept, unpacking) within 64 bits is
//! an event line: `label,pass,i,kind,distance,agreement,bp,payload`. A
//! false decode at limit L and least agreement G is a candidate with an
//! event of the kind at distance ≤ L and agreement ≥ G. Also per kind the
//! histogram of the candidates' best agreement (40 bins over −1…1), for
//! the share a least agreement leaves to run.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

use cat_ft8::decode::apriori::{ApConfig, Kind, KINDS};
use cat_ft8::decode::decoder::{apriori_decode, Work};
use cat_ft8::decode::hypothesis::{Found, SoftBits};
use cat_ft8::decode::soft::{soft_bits_amplitude_at, soft_bits_at};
use cat_ft8::decode::sync::refine;
use cat_ft8::decode::{
    Candidate, CandidateScratch, Decode, DecodeList, Decoder, FrontEnd, CANDIDATES,
};
use cat_ft8::ldpc::N;
use serde_json::json;

use crate::common::par_map;
use crate::sets::build;
use crate::{parse_config, provenance, Setup};

struct Cal {
    slots: u64,
    runs: u64,
    events: String,
    agree: [[u64; 40]; KINDS],
}

impl Cal {
    fn new() -> Self {
        Cal {
            slots: 0,
            runs: 0,
            events: String::new(),
            agree: [[0; 40]; KINDS],
        }
    }
    fn merge(&mut self, o: &Cal) {
        self.slots += o.slots;
        self.runs += o.runs;
        self.events.push_str(&o.events);
        for k in 0..KINDS {
            for b in 0..40 {
                self.agree[k][b] += o.agree[k][b];
            }
        }
    }
}

/// Whether soft-bit setting `soft` leaves out the amplitude
/// (`amplitude`) or first set (the last attempt's counted as the
/// amplitude's).
fn skip_soft(soft: SoftBits, amplitude: bool) -> bool {
    match soft {
        SoftBits::First => amplitude,
        SoftBits::Amplitude | SoftBits::Last => !amplitude,
        SoftBits::AmplitudeThenFirst => false,
    }
}

/// `ap` with every kind tried whatever its limit and agreement.
fn every_kind(ap: &ApConfig) -> ApConfig {
    let mut every = *ap;
    for r in &mut every.rules {
        r.limit = 255;
        r.min_agree = -2.0;
    }
    every
}

/// The largest rank any kind of `ap` runs on.
fn max_rank(ap: &ApConfig) -> usize {
    ap.rules
        .iter()
        .map(|r| usize::from(r.max_rank))
        .max()
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn count_slot(
    cal: &mut Cal,
    samples: &[f32],
    skip: usize,
    setup: &Setup,
    ap: &ApConfig,
    label: &str,
) {
    cal.slots += 1;
    let band = setup.band;
    let mut salt = 0xcbf2_9ce4_8422_2325u64;
    crate::common::fnv1a(&mut salt, label.as_bytes());
    let store_hints = crate::hints::for_slot(&[], &setup.hints, salt).expect("hk set");
    let hints = store_hints.hints();
    let mut front = Box::new(FrontEnd::new());
    let mut levels = vec![0u8; band.spectrogram_len()];
    let mut sync_buf = vec![0.0f32; Decoder::sync_scratch_len(band)];
    let mut scratch = Box::new(CandidateScratch::new());
    let mut work = Box::new(Work::new());
    let mut store = vec![Decode::EMPTY; setup.decodes];
    let full = setup.config;
    let mut cands = vec![Candidate::default(); CANDIDATES.max(full.candidate_capacity())];
    let mut pass = full.passes;
    let mut first = true;
    // All kinds evaluated whatever their limits.
    let every = every_kind(ap);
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
        if first {
            pass = rep.passes_run;
            first = false;
        }
        let listed: Vec<u128> = list
            .finish_payloads()
            .iter()
            .map(|d| d.payload.bits())
            .collect();
        let ranks = max_rank(ap);
        for i in usize::from(setup.hints.rank_from)..dec.candidates().len().min(ranks) {
            let failed = matches!(
                dec.decode_candidate_with_audio(i, &mut scratch, &audio, skip, |_| {}),
                Some(Err(_))
            );
            if !failed {
                continue;
            }
            let c = dec.candidates()[i];
            let spec = dec.spectrogram();
            let (fr, fb) = refine(spec, &c);
            let mut llr = [0.0f32; N];
            // A candidate with an erased symbol is not run on (nor
            // counted): the same rule as the decoder's.
            soft_bits_amplitude_at(spec, &c, fr, fb, full.llr_scale, &mut llr);
            if cat_ft8::decode::hypothesis::has_erased_symbol(&llr) {
                continue;
            }
            cal.runs += 1;
            let mut agree_now = [-2.0f32; KINDS];
            let mut lines = String::new();
            let soft_now = std::cell::Cell::new(0u8);
            let purity_now = std::cell::Cell::new(0.0f32);
            let mut seen = |f: &Found| {
                if f.distance + f.known <= if f.kind == Kind::Full { 64 } else { 100 }
                    && !listed.contains(&f.payload.bits())
                {
                    let _ = writeln!(
                        lines,
                        "{label},{pass},{i},{},{},{},{:.4},{},{:020x},{},{:.3},{}",
                        f.kind.number(),
                        f.distance,
                        f.known,
                        f.agree,
                        u8::from(f.bp),
                        f.payload.bits(),
                        soft_now.get(),
                        purity_now.get(),
                        c.score
                    );
                }
            };
            for amplitude in [true, false] {
                if skip_soft(full.ap_measure.soft, amplitude) {
                    continue;
                }
                soft_now.set(u8::from(amplitude));
                if amplitude {
                    soft_bits_amplitude_at(spec, &c, fr, fb, full.llr_scale, &mut llr);
                } else {
                    soft_bits_at(spec, &c, fr, fb, full.llr_scale, &mut llr);
                }
                // Each kind's best agreement before any is tried.
                for (k, b) in kind_agreements(&llr, &hints).into_iter().enumerate() {
                    agree_now[k] = agree_now[k].max(b);
                }
                purity_now.set(cat_ft8::decode::hypothesis::tone_purity(&llr));
                apriori_decode(
                    &llr,
                    i,
                    c.score,
                    &hints,
                    &every,
                    &full,
                    &mut work,
                    Some(&mut seen),
                    &mut 0,
                );
            }
            cal.events.push_str(&lines);
            for (hist, &best) in cal.agree.iter_mut().zip(&agree_now) {
                if best > -2.0 {
                    hist[(((best + 1.0) * 20.0) as usize).min(39)] += 1;
                }
            }
        }
        if pass <= 1 {
            break;
        }
        pass -= 1;
    }
}

/// Each kind's best hypothesis agreement on `llr` (−2: no hypothesis).
fn kind_agreements(llr: &[f32; N], h: &cat_ft8::decode::apriori::DecodeHints<'_>) -> [f32; KINDS] {
    use cat_ft8::decode::apriori::CQ_C28;
    use cat_ft8::decode::hypothesis::{best_pairs, Hyp};
    let mut out = [-2.0f32; KINDS];
    let at = |k: Kind| usize::from(k.number() - 1);
    if let (Some(a), Some(b)) = (h.own, h.other) {
        out[at(Kind::Full)] = 1.0;
        out[at(Kind::Qso)] = Hyp::fields(Kind::Qso, a, Some(b)).agreement(llr);
    }
    if let Some(a) = h.own {
        out[at(Kind::Own)] = Hyp::fields(Kind::Own, a, None).agreement(llr);
    }
    out[at(Kind::Cq)] = Hyp::fields(Kind::Cq, CQ_C28, None).agreement(llr);
    let mut top = [(
        0.0f32,
        Hyp {
            kind: Kind::Pair,
            mask: 0,
            value: 0,
        },
    ); 8];
    if best_pairs(llr, h.pairs, 1, -2.0, &mut top) > 0 {
        out[at(Kind::Pair)] = top[0].0;
    }
    out
}

pub fn ap_cal(cfg: &str, out: &Path, prefix: &str, from: usize, to: usize) -> Result<(), String> {
    let setup = parse_config(cfg)?;
    let ap = setup.ap.ok_or("apcal: CONFIG needs ap=")?;
    if setup.hints.kinds == 0 {
        return Err("apcal: CONFIG needs hk=".into());
    }
    // APCAL_BLOCK: one block by its exact name (a bench block such as
    // `main`) in place of PREFIX FROM..TO.
    let blocks: Vec<String> = match std::env::var("APCAL_BLOCK") {
        Ok(b) => vec![b],
        Err(_) => (from..=to).map(|b| format!("{prefix}{b:04}")).collect(),
    };
    // APCAL_SET: another set's slots (to count the candidates per slot
    // there, for the bound's n); `empty` by default.
    let set = std::env::var("APCAL_SET").unwrap_or_else(|_| "empty".into());
    let per = crate::sets::set_size(&set).ok_or("no such set")?;
    let total = blocks.len() * per;
    let t = Instant::now();
    let chunks = 512.min(total);
    // APCAL_SLOTS: a file of `block,index` lines, the only slots counted.
    let only: Option<std::collections::HashSet<String>> =
        std::env::var("APCAL_SLOTS").ok().map(|f| {
            fs::read_to_string(f)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect()
        });
    let parts = par_map(chunks, |c| {
        let mut cal = Cal::new();
        for i in (c..total).step_by(chunks) {
            let (block, index) = (&blocks[i / per], i % per);
            if only
                .as_ref()
                .is_some_and(|o| !o.contains(&format!("{block},{index}")))
            {
                continue;
            }
            let slot = build(&set, block, index);
            count_slot(
                &mut cal,
                &slot.samples,
                slot.skip,
                &setup,
                &ap,
                &format!("{block},{index}"),
            );
        }
        cal
    });
    let mut cal = Cal::new();
    for p in &parts {
        cal.merge(p);
    }
    let v = json!({"config": cfg, "prefix": prefix, "from": from, "to": to,
        "slots": cal.slots, "runs": cal.runs, "events": cal.events,
        "agree": cal.agree.iter().map(|a| a.to_vec()).collect::<Vec<_>>(),
        "provenance": provenance(), "seconds": t.elapsed().as_secs_f64()});
    fs::write(out, v.to_string()).map_err(|e| e.to_string())?;
    eprintln!(
        "{cfg} {prefix}{from:04}-{to:04}: {} slots in {:.0} s; candidates {}; event lines {}",
        cal.slots,
        t.elapsed().as_secs_f64(),
        cal.runs,
        cal.events.lines().count()
    );
    Ok(())
}

/// `apdbg CONFIG WAV HINTS`: pass 1 of WAV with CONFIG (no hints), then
/// every failed candidate's a-priori codewords (all kinds the hints file
/// enables, every limit), one line each: rank, score, frequency, dt,
/// kind, distance, agreement, bp, message.
pub fn ap_dbg(cfg: &str, wav: &str, hints_path: &str) -> Result<(), String> {
    use cat_ft8::decode::apriori::DecodeHints;
    use cat_ft8::message::{unpack, NoHashes};
    let setup = parse_config(cfg)?;
    let ap = setup.ap.ok_or("apdbg: CONFIG needs ap=")?;
    let w = cat_ft8::wav::read_wav_prefix(
        std::io::BufReader::new(fs::File::open(wav).map_err(|e| e.to_string())?),
        cat_ft8::SLOT_SAMPLES,
    )
    .map_err(|e| e.to_string())?;
    let samples: Vec<f32> = w
        .samples
        .iter()
        .map(|&x| f32::from(x) * (1.0 / 32_768.0))
        .collect();
    let text = fs::read_to_string(hints_path).map_err(|e| e.to_string())?;
    let (mut kinds, mut own, mut other, mut pairs) = (0u8, None, None, Vec::new());
    // A measurement tool: lines it cannot read are left out.
    let call = |c: &str| {
        if c == "CQ" {
            Some(2)
        } else {
            DecodeHints::call(c)
        }
    };
    for line in text.lines() {
        let v: Vec<&str> = line.split_whitespace().collect();
        match v.as_slice() {
            ["kinds", b] => kinds = u8::from_str_radix(b, 2).unwrap_or(0),
            ["own", c] => own = DecodeHints::call(c),
            ["other", c] => other = DecodeHints::call(c),
            ["pair", x, y] => {
                if let (Some(x), Some(y)) = (call(x), call(y)) {
                    pairs.push([x, y]);
                }
            }
            _ => {}
        }
    }
    let hints = DecodeHints {
        kinds,
        own,
        other,
        pairs: &pairs,
    };
    let band = setup.band;
    let mut front = Box::new(FrontEnd::new());
    let mut levels = vec![0u8; band.spectrogram_len()];
    let mut sync_buf = vec![0.0f32; Decoder::sync_scratch_len(band)];
    let mut scratch = Box::new(CandidateScratch::new());
    let mut work = Box::new(Work::new());
    let mut store = vec![Decode::EMPTY; setup.decodes];
    let full = setup.config.with_passes(1);
    let mut cands = vec![Candidate::default(); CANDIDATES.max(full.candidate_capacity())];
    let mut dec = Decoder::new(
        &mut front,
        &mut levels,
        &mut sync_buf,
        &mut cands,
        band,
        full,
    )
    .map_err(|e| e.to_string())?;
    let mut list = DecodeList::new(&mut store);
    let mut audio = samples.clone();
    dec.decode_passes(&mut audio, 0, &mut scratch, &mut list);
    let every = every_kind(&ap);
    for i in 0..dec.candidates().len().min(max_rank(&ap)) {
        if !matches!(
            dec.decode_candidate_with_audio(i, &mut scratch, &audio, 0, |_| {}),
            Some(Err(_))
        ) {
            continue;
        }
        let c = dec.candidates()[i];
        let spec = dec.spectrogram();
        let (fr, fb) = refine(spec, &c);
        let (freq, dt) = crate::record::position(spec, &c);
        let mut llr = [0.0f32; N];
        println!("cand {i} {} {freq:.1} {dt:.2}", c.score);
        let mut seen = |f: &Found| {
            let m = unpack(&f.payload, &mut NoHashes)
                .map(|m| m.to_string())
                .unwrap_or_default();
            println!(
                "{i} {} {freq:.1} {dt:.2} {} {} {} {:.3} {} {m}",
                c.score,
                f.kind.name(),
                f.distance,
                f.known,
                f.agree,
                u8::from(f.bp)
            );
        };
        for amplitude in [true, false] {
            if skip_soft(full.ap_measure.soft, amplitude) {
                continue;
            }
            if amplitude {
                soft_bits_amplitude_at(spec, &c, fr, fb, full.llr_scale, &mut llr);
            } else {
                soft_bits_at(spec, &c, fr, fb, full.llr_scale, &mut llr);
            }
            print!("{} ", if amplitude { "A" } else { "F" });
            apriori_decode(
                &llr,
                i,
                c.score,
                &hints,
                &every,
                &full,
                &mut work,
                Some(&mut seen),
                &mut 0,
            );
        }
    }
    Ok(())
}
