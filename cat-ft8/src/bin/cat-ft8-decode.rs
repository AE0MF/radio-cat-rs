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

//! `cat-ft8-decode FILE.wav [--config host|small[,passes=N][,osd=C:T[:T2]|off][,osd2=L:T2|off][,retry=N][,msd=S:T2|off][,lone=X|off]] [--hints FILE] [--raw] [--profile]`
//!
//! Decodes one FT8 slot from a 12 kHz mono 16-bit WAV file and prints one
//! JSON object per decode, in output format version 0 (see the crate docs,
//! "Decode command output"). The file's first 15 s are the slot: a shorter
//! file is decoded as a partial slot, and anything after 15 s is ignored.
//! The configuration's pass count is used (`passes=N` sets it, 1–3): after
//! each pass but the last, its decodes are subtracted from the audio and
//! the residual decoded again; the output lists every decode once, in the
//! order found, with the pass that found it. `osd=C:T` sets the
//! ordered-statistics decoding (`decode::OsdConfig::new(C, T)`: OSD-1 on
//! each pass's first C candidates whose belief propagation failed,
//! accepting a codeword at most T bits from the hard decisions; with
//! `:T2` a second tier up to T2 bits on the second attempt's soft bits,
//! `OsdConfig::with_tier2`): `host` has it on at 10:21:31, `small` off;
//! `osd=off` (or `osd=0:T`) turns it off (the output is then as without
//! it). `osd2=L:T2` adds order 2 in the second attempt's OSD over pairs
//! of the L least reliable basis rows, its codewords' second tier up to
//! T2 bits (`decode::DecodeConfig::with_order2` with
//! `decode::Order2Config::new(L, T2)`; 32:28 in `host`, and L 0
//! or 1 is off), where OSD runs (the command's candidates always have the
//! slot's audio); `osd2=off` turns it off, and `osd=` leaves it alone.
//! `retry=N` sets the second attempt on those of each pass's first N
//! candidates that the first attempt fails on
//! (`decode::DecodeConfig::retry`; 10 in `host` and `small`, 0 turns it
//! off). `msd=S:T2` sets the multi-symbol attempt on those of them the
//! second attempt fails on whose sync score is at least S, its OSD-1's
//! second tier up to T2 bits (`decode::MultiSymbolConfig::new(S, T2)`;
//! 3000:28 in `host`, off in `small`); `msd=off` turns it off. A tier-2 decode's line ends with `"tier2": true`. `lone=X` runs pass 2 after a
//! single pass-1 decode to subtract only if its SNR is at least X dB
//! (`decode::DecodeConfig::lone_decode_min_snr`; `host` has −17, `small`
//! runs one pass); `lone=off` always runs it. `--profile` adds per-pass keys when more than one
//! pass is configured.
//! `--hints FILE` (with `host` only) decodes with a-priori hints
//! (`decode::apriori::DecodeHints`; lines `kinds BITS` (the five kinds'
//! bits, `full` last), `own CALL`, `other CALL` and `pair A B`, where A may
//! be `CQ`, every call a plain standard call; blank lines allowed, any
//! other line an error) and the host presets' a-priori settings
//! (`decode::apriori::ApConfig::HOST`, also `ap=host`, which needs
//! `--hints`); an a-priori decode's line ends with `"ap": KIND`. Built
//! with the `profile` feature it also takes the measurement settings
//! (`decode::hypothesis::apply_setting`).
//! Exit status 0 on success (with or without decodes), 1 on an error, 2 on
//! a usage error.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Write as _};
use std::ops::ControlFlow;
use std::process::ExitCode;
use std::time::Instant;

use cat_ft8::decode::apriori::{ApConfig, DecodeHints, CQ_C28, KINDS};
use cat_ft8::decode::{
    Band, Candidate, CandidateScratch, Decode, DecodeConfig, DecodeList, Decoder, FrontEnd,
    MultiSymbolConfig, Order2Config, OsdConfig, PassEvent, PassReport, PassStep, PassesReport,
    Stage, HOST_DECODES, SMALL_DECODES, TABLE_BYTES,
};
use cat_ft8::message::CallTable;
use cat_ft8::{wav, SAMPLE_RATE, SLOT_SAMPLES};

/// The options after `host` or `small` in `--config`, for the usage and
/// its error (one spelling).
macro_rules! config_options {
    () => {
        "[,passes=N][,osd=C:T[:T2]|off][,osd2=L:T2|off][,retry=N][,msd=S:T2|off][,lone=X|off][,ap=host]"
    };
}

const USAGE: &str = concat!(
    "usage: cat-ft8-decode FILE.wav [--config host|small",
    config_options!(),
    "] [--hints FILE] [--raw] [--profile]"
);

/// Calls remembered for hashed-call messages within the file.
const CALLS: usize = 64;

/// A configuration as the command uses it: decoder settings, band and
/// decode capacity.
#[derive(Clone, Copy)]
struct Setup {
    name: &'static str,
    config: DecodeConfig,
    band: Band,
    decodes: usize,
    /// A-priori settings (with `--hints`).
    ap: Option<ApConfig>,
    /// Whether it may take hints (`host` only).
    hints: bool,
}

/// The host configuration: 100–3100 Hz, sum-product, 128 decodes.
const HOST: Setup = Setup {
    name: "host",
    config: DecodeConfig::HOST,
    band: Band::DEFAULT,
    decodes: HOST_DECODES,
    ap: None,
    hints: true,
};

/// The small-target configuration: 200–2900 Hz, min-sum, 64 decodes.
const SMALL: Setup = Setup {
    name: "small",
    config: DecodeConfig::SMALL,
    band: Band::SMALL,
    decodes: SMALL_DECODES,
    ap: None,
    hints: false,
};

struct Args {
    path: String,
    setup: Setup,
    raw: bool,
    profile: bool,
    /// A-priori hints file.
    hints: Option<String>,
}

/// What the command line asks for.
#[allow(clippy::large_enum_variant)]
enum Parsed {
    Run(Args),
    Help,
}

fn parse() -> Result<Parsed, String> {
    let mut it = std::env::args().skip(1);
    let mut a = Args {
        path: String::new(),
        setup: HOST,
        raw: false,
        profile: false,
        hints: None,
    };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => a.setup = parse_config(it.next().as_deref())?,
            "--raw" => a.raw = true,
            "--hints" => {
                let f = it
                    .next()
                    .ok_or_else(|| format!("--hints needs a file\n{USAGE}"))?;
                a.hints = Some(f);
            }
            "--profile" => a.profile = true,
            "-h" | "--help" => return Ok(Parsed::Help),
            s if s.starts_with("--") => return Err(format!("unknown option {s}\n{USAGE}")),
            s if a.path.is_empty() => a.path = s.to_string(),
            s => return Err(format!("unexpected argument {s}\n{USAGE}")),
        }
    }
    if a.path.is_empty() {
        return Err(USAGE.into());
    }
    if a.hints.is_some() && !a.setup.hints {
        return Err(format!("--hints needs --config host\n{USAGE}"));
    }
    if a.setup.ap.is_some() && a.hints.is_none() {
        return Err(format!("a-priori settings need --hints\n{USAGE}"));
    }
    if a.setup.ap.is_some_and(|ap| ap.check().is_err()) {
        return Err(format!("a-priori settings out of range\n{USAGE}"));
    }
    Ok(Parsed::Run(a))
}

/// `host` or `small`, optionally followed by `,passes=N` (1–3),
/// `,osd=C:T` or `,osd=C:T:T2` (C 0–65 535 candidates, T and T2 0–255
/// bits) or `,osd=off`, `,osd2=L:T2` (L and T2 0–255) or `,osd2=off`,
/// `,retry=N` (0–65 535 candidates), `,msd=S:T2`
/// (S a sync score, T2 0–255 bits) or `,msd=off`, and `,lone=X`
/// (dB, finite) or `,lone=off`.
fn parse_config(spec: Option<&str>) -> Result<Setup, String> {
    let bad = || {
        format!(
            "--config needs host or small{}, not {spec:?}\n{USAGE}",
            config_options!()
        )
    };
    let mut parts = spec.ok_or_else(bad)?.split(',');
    let mut setup = match parts.next() {
        Some("host") => HOST,
        Some("small") => SMALL,
        _ => return Err(bad()),
    };
    for kv in parts {
        match kv.split_once('=') {
            Some(("passes", n)) => {
                let n: u8 = n.parse().map_err(|_| bad())?;
                if !(1..=DecodeConfig::MAX_PASSES).contains(&n) {
                    return Err(format!(
                        "passes must be 1 to {}, not {n}\n{USAGE}",
                        DecodeConfig::MAX_PASSES
                    ));
                }
                setup.config = setup.config.with_passes(n);
            }
            Some(("osd", "off")) => setup.config = setup.config.with_osd(None),
            Some(("osd", ct)) => {
                let (c, t) = ct.split_once(':').ok_or_else(bad)?;
                let (t, t2) = t.split_once(':').map_or((t, None), |(t, t2)| (t, Some(t2)));
                let (c, t): (u16, u8) = match (c.parse(), t.parse()) {
                    (Ok(c), Ok(t)) => (c, t),
                    _ => return Err(bad()),
                };
                let t2: u8 = match t2.map(str::parse) {
                    None => t,
                    Some(Ok(t2)) => t2,
                    Some(Err(_)) => return Err(bad()),
                };
                // One representation of "off": zero candidates is None.
                let osd = OsdConfig::new(c, t).with_tier2(t2);
                setup.config = setup.config.with_osd((c > 0).then_some(osd));
            }
            Some(("retry", n)) => {
                let n: u16 = n.parse().map_err(|_| bad())?;
                setup.config = setup.config.with_retry(n);
            }
            Some(("osd2", "off")) => setup.config = setup.config.with_order2(None),
            Some(("osd2", lt)) => {
                let (rows, t2) = lt.split_once(':').ok_or_else(bad)?;
                let (rows, t2): (u8, u8) = match (rows.parse(), t2.parse()) {
                    (Ok(rows), Ok(t2)) => (rows, t2),
                    _ => return Err(bad()),
                };
                setup.config = setup.config.with_order2(Some(Order2Config::new(rows, t2)));
            }
            Some(("msd", "off")) => setup.config = setup.config.with_multi_symbol(None),
            Some(("msd", st)) => {
                let (score, t2) = st.split_once(':').ok_or_else(bad)?;
                let (score, t2): (i32, u8) = match (score.parse(), t2.parse()) {
                    (Ok(score), Ok(t2)) => (score, t2),
                    _ => return Err(bad()),
                };
                let msd = MultiSymbolConfig::new(score, t2);
                setup.config = setup.config.with_multi_symbol(Some(msd));
            }
            #[cfg(not(feature = "profile"))]
            Some(("ap", "host")) => {
                setup.ap = Some(ApConfig::HOST);
                #[cfg(feature = "profile")]
                {
                    let host = cat_ft8::decode::hypothesis::Measure::HOST;
                    setup.config = setup.config.with_ap_measure(host);
                }
            }
            #[cfg(feature = "profile")]
            Some((k, v)) if k.starts_with("ap") => {
                let mut m = setup.config.ap_measure;
                match cat_ft8::decode::hypothesis::apply_setting(&mut setup.ap, &mut m, k, v) {
                    Ok(true) => setup.config = setup.config.with_ap_measure(m),
                    Ok(false) => return Err(bad()),
                    Err(e) => return Err(format!("{kv}: {e}\n{USAGE}")),
                }
            }
            Some(("lone", "off")) => setup.config = setup.config.with_lone_decode_min_snr(None),
            Some(("lone", x)) => {
                let x: f32 = x.parse().map_err(|_| bad())?;
                if !x.is_finite() {
                    return Err(bad());
                }
                setup.config = setup.config.with_lone_decode_min_snr(Some(x));
            }
            _ => return Err(bad()),
        }
    }
    Ok(setup)
}

/// `s` as a JSON string literal.
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `x` with `decimals` places, as a JSON number (never `-0`; `null` if not
/// finite).
fn json_number(x: f64, decimals: usize) -> String {
    if !x.is_finite() {
        return "null".into();
    }
    let s = format!("{x:.decimals$}");
    if s.trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        s.trim_start_matches('-').to_string()
    } else {
        s
    }
}

/// The fields every decode line starts with.
fn common_fields(d: &Decode) -> String {
    format!(
        "\"freq\": {}, \"dt\": {}, \"snr\": {}",
        json_number(f64::from(d.freq_hz), 1),
        json_number(f64::from(d.dt), 2),
        json_number(f64::from(d.snr_db).round(), 0),
    )
}

/// The fields every decode line ends with; `pass` is the pass that found
/// it (from 1). A tier-2 decode's ends with `"tier2": true`; no other's
/// has the key.
fn tail_fields(d: &Decode, pass: u8) -> String {
    format!(
        "\"pass\": {pass}, \"candidate\": {}, \"hard_errors\": {}, \"rounds\": {}, \"score\": {}{}",
        d.candidate,
        d.hard_errors,
        d.rounds,
        d.score(),
        if d.tier2() { ", \"tier2\": true" } else { "" }
    ) + &match d.apriori() {
        Some(k) => format!(", \"ap\": \"{}\"", k.name()),
        None => String::new(),
    }
}

/// One line for an unpacked decode.
fn decode_line(d: &Decode, pass: u8, text: &str) -> String {
    format!(
        "{{{}, \"message\": {}, {}}}",
        common_fields(d),
        json_string(text),
        tail_fields(d, pass)
    )
}

/// One `--raw` line for a decode whose payload did not unpack.
fn raw_line(d: &Decode, pass: u8, error: &str) -> String {
    let hex: String = d
        .payload
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let (i3, n3) = (d.payload.i3(), d.payload.n3());
    let kind = if i3 == 0 {
        format!("0.{n3}")
    } else {
        format!("{i3}")
    };
    format!(
        "{{{}, \"payload\": \"{hex}\", \"type\": \"{kind}\", \"unpacked\": false, \"error\": {}, {}}}",
        common_fields(d),
        json_string(error),
        tail_fields(d, pass)
    )
}

/// The steps of a pass as the profile names them, in the order of
/// [`Times::steps`].
const STEPS: [&str; 4] = ["subtract", "feed", "sync", "candidates"];

/// Most passes.
const PASSES: usize = DecodeConfig::MAX_PASSES as usize;

/// Seconds booked to each step of each pass and to each candidate stage
/// (over every pass).
#[derive(Default)]
struct Times {
    /// Per pass (from pass 1), per step of [`STEPS`].
    steps: [[f64; STEPS.len()]; PASSES],
    /// Per [`Stage`], by [`Stage::index`].
    stages: [f64; Stage::ALL.len()],
}

impl Times {
    /// Books `t` seconds to `step` of pass `pass`.
    fn add(&mut self, pass: u8, step: PassStep, t: f64) {
        let k = match step {
            PassStep::Subtract => 0,
            PassStep::Feed => 1,
            PassStep::Sync => 2,
            PassStep::Candidate(stage) => {
                self.stages[stage.index()] += t;
                3
            }
        };
        self.steps[usize::from(pass) - 1][k] += t;
    }

    /// Step `k`'s seconds over every pass.
    fn step(&self, k: usize) -> f64 {
        self.steps.iter().map(|p| p[k]).sum()
    }
}

/// The `--profile` line: per-pass keys follow the others when more than one
/// pass is configured. The subtractions between passes take their working
/// storage from the spectrogram's buffer, so `peak_bytes` covers them.
fn profile_line(
    setup: &Setup,
    seconds: &[(String, f64)],
    slot: &PassesReport,
    passes: &[PassReport],
) -> String {
    let band = setup.band;
    let memory = [
        ("front_end_bytes", std::mem::size_of::<FrontEnd>()),
        ("spectrogram_bytes", band.spectrogram_len()),
        ("sync_scratch_bytes", Decoder::sync_scratch_len(band) * 4),
        (
            "candidates_bytes",
            setup.config.candidate_capacity() * std::mem::size_of::<Candidate>(),
        ),
        (
            "candidate_scratch_bytes",
            std::mem::size_of::<CandidateScratch>(),
        ),
        (
            "decode_list_bytes",
            setup.decodes * std::mem::size_of::<Decode>(),
        ),
        ("call_table_bytes", std::mem::size_of::<CallTable<CALLS>>()),
    ];
    let mut peak: usize = memory.iter().map(|m| m.1).sum();
    let multi = setup.config.passes > 1;
    // The slot's samples as `f32`, overwritten with the residual.
    let residual = SLOT_SAMPLES * std::mem::size_of::<f32>();
    if multi {
        peak += residual;
    }
    let (lo, hi) = band.range_hz();
    let mut out = format!(
        "{{\"profile\": {{\"format\": 0, \"config\": {}, \"band_lo_hz\": {}, \"band_hi_hz\": {}, \"decode_capacity\": {}",
        json_string(setup.name),
        json_number(f64::from(lo), 1),
        json_number(f64::from(hi), 1),
        setup.decodes
    );
    for (k, v) in seconds {
        let _ = write!(out, ", \"{k}_seconds\": {}", json_number(*v, 6));
    }
    for (k, v) in memory {
        let _ = write!(out, ", \"{k}\": {v}");
    }
    if multi {
        let _ = write!(out, ", \"residual_bytes\": {residual}");
    }
    let _ = write!(
        out,
        ", \"peak_bytes\": {peak}, \"static_table_bytes\": {TABLE_BYTES}"
    );
    let r = &slot.report;
    for (k, v) in [
        ("candidates_found", r.candidates_found),
        ("candidates_kept", r.candidates_kept),
        ("candidates_dropped", r.candidates_dropped),
        ("decoded", r.decoded),
        ("decodes_truncated", r.decodes_truncated),
        ("duplicates", r.duplicates),
        ("all_zero_rejected", r.all_zero_rejected),
        ("crc_failed", r.crc_failed),
        ("last_attempt_crc_failed", r.last_attempt_crc_failed),
        ("not_converged", r.not_converged),
        ("rows_filled", r.rows_filled),
        ("sanitised_samples", r.sanitised_samples),
        ("clamped_samples", r.clamped_samples),
        ("skipped_samples", r.skipped_samples),
        ("floored_levels", r.floored_levels),
        ("top_levels", r.top_levels),
    ] {
        let _ = write!(out, ", \"{k}\": {v}");
    }
    if multi {
        let _ = write!(
            out,
            ", \"passes\": {}, \"passes_run\": {}, \"passes_end\": {}",
            setup.config.passes,
            slot.passes_run,
            json_string(slot.end.name())
        );
        for p in passes {
            let r = &p.report;
            for (k, v) in [
                ("subtracted", p.subtracted),
                ("candidates_found", r.candidates_found),
                ("candidates_kept", r.candidates_kept),
                ("candidates_dropped", r.candidates_dropped),
                ("decoded", r.decoded),
                ("decodes_truncated", r.decodes_truncated),
                ("duplicates", r.duplicates),
                ("earlier_pass_duplicates", p.earlier_duplicates),
                ("all_zero_rejected", r.all_zero_rejected),
                ("crc_failed", r.crc_failed),
                ("last_attempt_crc_failed", r.last_attempt_crc_failed),
                ("not_converged", r.not_converged),
                ("bp_rounds", p.bp_rounds),
            ] {
                let _ = write!(out, ", \"pass{}_{k}\": {v}", p.pass);
            }
        }
    }
    out.push_str("}}");
    out
}

/// A hints file's contents.
struct HintsFile {
    kinds: u8,
    own: Option<u32>,
    other: Option<u32>,
    pairs: Vec<[u32; 2]>,
}

/// Reads a hints file: `kinds BITS`, `own CALL`, `other CALL` and `pair A
/// B` lines (A may be `CQ`), blank lines allowed; any other line, a call
/// that is not a plain standard call or bits beyond the kinds' is an
/// error naming the line.
fn read_hints(path: &str) -> Result<HintsFile, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut h = HintsFile {
        kinds: 0,
        own: None,
        other: None,
        pairs: Vec::new(),
    };
    for (n, line) in text.lines().enumerate() {
        let bad = |what: &str| format!("{path}:{}: {what}: {line:?}", n + 1);
        let call = |c: &str| DecodeHints::call(c).ok_or_else(|| bad("not a plain standard call"));
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            [] => {}
            ["kinds", b] => {
                h.kinds = u8::from_str_radix(b, 2)
                    .ok()
                    .filter(|&k| k < 1 << KINDS)
                    .ok_or_else(|| bad("kinds needs up to five bits"))?
            }
            ["own", c] => h.own = Some(call(c)?),
            ["other", c] => h.other = Some(call(c)?),
            ["pair", x, y] => {
                let x = if *x == "CQ" { CQ_C28 } else { call(x)? };
                h.pairs.push([x, call(y)?]);
            }
            _ => return Err(bad("not a hints line")),
        }
    }
    Ok(h)
}

fn run(a: &Args) -> Result<(), String> {
    let t_read = Instant::now();
    let file = File::open(&a.path).map_err(|e| format!("{}: {e}", a.path))?;
    // Only the first slot's samples are read.
    let w = wav::read_wav_prefix(BufReader::new(file), SLOT_SAMPLES)
        .map_err(|e| format!("{}: {e}", a.path))?;
    if w.sample_rate != SAMPLE_RATE {
        return Err(format!(
            "{}: sample rate {} Hz; cat-ft8-decode needs {SAMPLE_RATE} Hz (resample first)",
            a.path, w.sample_rate
        ));
    }
    if w.channels != 1 {
        return Err(format!(
            "{}: {} channels; cat-ft8-decode needs mono",
            a.path, w.channels
        ));
    }
    let read = t_read.elapsed().as_secs_f64();

    let band = a.setup.band;
    let mut front = Box::new(FrontEnd::new());
    let mut levels = vec![0u8; band.spectrogram_len()];
    let mut sync = vec![0.0f32; Decoder::sync_scratch_len(band)];
    // As many candidates as the configuration keeps
    // (`DecodeConfig::candidate_capacity`), not the recommended `CANDIDATES`.
    let mut candidates = vec![Candidate::default(); a.setup.config.candidate_capacity()];
    let mut decoder = Decoder::new(
        &mut front,
        &mut levels,
        &mut sync,
        &mut candidates,
        band,
        a.setup.config,
    )
    .map_err(|e| e.to_string())?;
    let mut scratch = Box::new(CandidateScratch::new());
    let mut entries = vec![Decode::EMPTY; a.setup.decodes];
    let mut list = DecodeList::new(&mut entries);

    // Every pass, timed step by step (`PassStep`); one pass is `feed` and
    // `decode`. The samples as `f32` (exactly what `feed_i16` takes), which
    // further passes overwrite with the residual.
    let mut audio: Vec<f32> = w
        .samples
        .iter()
        .map(|&x| f32::from(x) * (1.0 / 32_768.0))
        .collect();
    let mut times = Times::default();
    let mut passes: Vec<PassReport> = Vec::new();
    let mut last = Instant::now();
    let store = a.hints.as_deref().map(read_hints).transpose()?;
    let hints = store.as_ref().map(|h| DecodeHints {
        kinds: h.kinds,
        own: h.own,
        other: h.other,
        pairs: &h.pairs,
    });
    // `--hints` with no `ap=` setting: the host presets' settings.
    let ap = a.setup.ap.unwrap_or(ApConfig::HOST);
    let mut event = |e: PassEvent<'_>| {
        let now = Instant::now();
        match e {
            PassEvent::Step { pass, step } => times.add(pass, step, (now - last).as_secs_f64()),
            PassEvent::Done(r) => passes.push(*r),
            _ => {}
        }
        last = Instant::now();
        ControlFlow::Continue(())
    };
    // No hints: the plain decode, which compiles with no a-priori code.
    let slot = match &hints {
        Some(h) => {
            decoder.decode_passes_hinted(&mut audio, 0, &mut scratch, &mut list, h, &ap, &mut event)
        }
        None => decoder.decode_passes_staged(&mut audio, 0, &mut scratch, &mut list, &mut event),
    };
    let t = Instant::now();
    let mut lines = Vec::new();
    let mut table: CallTable<CALLS> = CallTable::new();
    // The pass of list entry `i`: the last pass that began at or before it.
    let pass_of = |i: usize| {
        passes
            .iter()
            .rev()
            .find(|p| p.first <= i)
            .map_or(1, |p| p.pass)
    };
    let mut i = 0;
    list.finish(&mut table, |d, text| {
        let pass = pass_of(i);
        i += 1;
        match text {
            Ok(text) => lines.push(decode_line(d, pass, text)),
            Err(e) if a.raw => lines.push(raw_line(d, pass, &e.to_string())),
            Err(_) => {}
        }
    });
    let finish = t.elapsed().as_secs_f64();

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in &lines {
        writeln!(out, "{line}").map_err(|e| e.to_string())?;
    }
    if a.profile {
        // The fixed keys first, in the order of format version 0; then
        // `subtract` and the per-pass keys.
        let [subtract, feed, search, cands] = [0, 1, 2, 3].map(|k| times.step(k));
        let mut keys: Vec<(String, f64)> = vec![
            ("read".into(), read),
            ("feed".into(), feed),
            ("sync".into(), search),
            ("candidates".into(), cands),
        ];
        // The candidate stage split up; these sum to about `candidates`.
        for stage in Stage::ALL {
            keys.push((stage.name().into(), times.stages[stage.index()]));
        }
        keys.push(("finish".into(), finish));
        keys.push(("total".into(), feed + search + cands + subtract + finish));
        if a.setup.config.passes > 1 {
            keys.push(("subtract".into(), subtract));
            for p in 1..=passes.len() {
                for (k, step) in STEPS.iter().enumerate() {
                    if p > 1 || k > 0 {
                        keys.push((format!("pass{p}_{step}"), times.steps[p - 1][k]));
                    }
                }
            }
        }
        writeln!(out, "{}", profile_line(&a.setup, &keys, &slot, &passes))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(Parsed::Run(a)) => a,
        Ok(Parsed::Help) => {
            println!("{USAGE}");
            println!("  --config host   100–3100 Hz, sum-product, three passes, OSD-1 10:21:31, second attempt on 10 with order 2 at 32:28, multi-symbol attempt at 3000:28, 128 decodes (the default)");
            println!("  --config small  200–2900 Hz, min-sum, second attempt on 10, 64 decodes");
            println!("  ,passes=N       after either: decode in N passes (1–3), subtracting each pass's decodes");
            println!("  ,osd=C:T|off    OSD-1 on each pass's first C failed candidates, at most T bits; off (or 0:T) turns it off");
            println!("  ,osd=C:T:T2     as C:T, with a second tier up to T2 bits on the second attempt (standard messages only)");
            println!("  ,retry=N        a second attempt (amplitude soft bits) on those of each pass's first N candidates the first fails on; 0 turns it off");
            println!("  ,osd2=L:T2|off  order 2 in the second attempt's OSD over pairs of the L least reliable basis rows, second tier up to T2 bits (where OSD runs; the candidates here always have the audio); off turns it off");
            println!("  ,msd=S:T2|off   a third attempt (multi-symbol soft bits from the audio) on those the second fails on of sync score at least S, OSD-1's second tier up to T2 bits; off turns it off");
            println!("  ,ap=host        with --hints: the host presets' a-priori settings (the default with --hints)");
            println!("  --hints FILE    (host only) a-priori decoding with hints: lines kinds BITS, own CALL, other CALL, pair A B (A may be CQ)");
            println!("  --raw           also print decodes whose payload did not unpack");
            println!("  --profile       add one line of timings, memory and counts");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cat-ft8-decode: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(json_string("CQ K1ABC FN42"), "\"CQ K1ABC FN42\"");
        assert_eq!(json_string("a\"b\\c\nd\u{1}"), "\"a\\\"b\\\\c\\nd\\u0001\"");
        let parsed: String = serde_json::from_str(&json_string("<...> \"x\" \t\u{7f}")).unwrap();
        assert_eq!(parsed, "<...> \"x\" \t\u{7f}");
    }

    #[test]
    fn numbers_never_print_negative_zero() {
        assert_eq!(json_number(-0.001, 2), "0.00");
        assert_eq!(json_number(-0.4, 0), "0");
        assert_eq!(json_number(-12.6, 0), "-13");
        assert_eq!(json_number(1500.04, 1), "1500.0");
        assert_eq!(json_number(f64::NAN, 1), "null");
    }
}
