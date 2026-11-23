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

//! A-priori decoding's internals ([`super::apriori`]): the hypotheses,
//! their agreement with the soft bits, the tone purity and the distances.
//! Crate-private; public with the `profile`
//! feature for the measurement benches only (UNSTABLE).

#[cfg(feature = "profile")]
use super::apriori::ApConfig;
use super::apriori::Kind;
use crate::crc;
use crate::ldpc::{self, N};
use crate::message::{unpack, NoHashes, Payload, MAXGRID4};

/// The soft bits the hypotheses run on (measurement; the decoder's own
/// setting is [`SoftBits::Amplitude`]).
#[cfg_attr(not(feature = "profile"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoftBits {
    /// The first attempt's (tone power).
    First,
    /// The second attempt's (tone amplitude), taken again where a later
    /// attempt overwrote them.
    Amplitude,
    /// The last attempt's, as they stand.
    Last,
    /// The amplitude's, then the first's.
    AmplitudeThenFirst,
}

/// What an a-priori decode's `rounds` reports (measurement; the decoder's
/// own is [`Trace::Rounds`]).
#[cfg_attr(not(feature = "profile"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trace {
    /// Belief propagation's rounds (0: OSD-1's codeword or a whole
    /// message), as without measurement.
    Rounds,
    /// The hypothesis's agreement, in hundredths.
    Agreement,
    /// The candidate's tone purity, in hundredths.
    Purity,
}

/// [`ApConfig`]'s measurement-only modes (the `profile` feature).
#[cfg(feature = "profile")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    /// The soft bits the hypotheses run on.
    pub soft: SoftBits,
    /// The distance tested: over all 174 bits (true), or over the bits a
    /// hypothesis does not fix (false).
    pub total: bool,
    /// Whether an a-priori decode is subtracted before the next pass on its
    /// own evidence (otherwise only once confirmed, as a tier-2 decode).
    pub subtract: bool,
    /// What an a-priori decode's `rounds` reports.
    pub trace: Trace,
}

#[cfg(feature = "profile")]
impl Measure {
    /// The decoder's own behaviour.
    pub const HOST: Measure = Measure {
        soft: SoftBits::Amplitude,
        total: true,
        subtract: false,
        trace: Trace::Rounds,
    };
}

/// Applies one `KEY=VALUE` setting of the measurement tools (the decode
/// command built with `profile`, and the bench) to `ap` (`None`: no
/// settings yet). Returns `Ok(false)` if `key` is not an a-priori setting.
///
/// `ap=host` ([`ApConfig::HOST`]); `ap=R:L1/L2/L3/L4/L5` (rank limit R
/// for every kind but the two-call kind, which keeps an earlier setting's,
/// and the limits by kind number, on [`ApConfig::new`] if nothing came
/// before); then, each after an `ap=`: `aps0=S/…` least sync scores and
/// `apg=G/…` least agreements by kind (a shorter list repeats its last);
/// `aps` scale, `apr` rounds, `apt` pairs tried, `apso` soft bits (0
/// first, 1 amplitude, 2 last, 3 amplitude then first), `aptot` total
/// distance (0/1), `apsub` subtraction (0/1), `apq` the two-call kind's
/// rank limit, `apmp` purity limit, `aptr` trace (0 rounds, 1 agreement, 2
/// purity).
#[cfg(feature = "profile")]
pub fn apply_setting(
    ap: &mut Option<ApConfig>,
    key: &str,
    value: &str,
) -> Result<bool, &'static str> {
    use super::apriori::KINDS;
    fn list<T: core::str::FromStr + Copy>(v: &str) -> Result<[T; KINDS], &'static str> {
        let mut out: Option<[T; KINDS]> = None;
        let mut last = None;
        for (i, x) in v.split('/').enumerate().take(KINDS) {
            let x: T = x.parse().map_err(|_| "a bad number in a list")?;
            let o = out.get_or_insert([x; KINDS]);
            o[i..].fill(x);
            last = Some(i);
        }
        last.and(out).ok_or("an empty list")
    }
    let num = |v: &str| v.parse::<f32>().map_err(|_| "a bad number");
    match key {
        "ap" if value == "host" => *ap = Some(ApConfig::HOST),
        "ap" => {
            let (r, l) = value
                .split_once(':')
                .ok_or("ap needs host or R:L1/L2/L3/L4/L5")?;
            let r: u16 = r.parse().map_err(|_| "ap: a bad rank")?;
            let mut limits = [0u8; KINDS];
            for (i, x) in l.split('/').enumerate().take(KINDS) {
                limits[i] = x.parse().map_err(|_| "ap: a bad limit")?;
            }
            let mut a = ap.unwrap_or(ApConfig::new(r, limits));
            for k in Kind::ALL {
                let rule = &mut a.rules[k.index()];
                rule.limit = limits[k.index()];
                if k != Kind::Qso {
                    rule.max_rank = r;
                }
            }
            *ap = Some(a);
        }
        _ => {
            let a = match key {
                "aps0" | "apg" | "aps" | "apr" | "apt" | "apso" | "aptot" | "apsub" | "apq"
                | "apmp" | "aptr" => ap.as_mut().ok_or("an a-priori setting needs ap= first")?,
                _ => return Ok(false),
            };
            match key {
                "aps0" => {
                    let v: [i32; KINDS] = list(value)?;
                    for (r, s) in a.rules.iter_mut().zip(v) {
                        r.min_score = s;
                    }
                }
                "apg" => {
                    let v: [f32; KINDS] = list(value)?;
                    for (r, g) in a.rules.iter_mut().zip(v) {
                        r.min_agree = g;
                    }
                }
                "aps" => a.scale = num(value)?,
                "apr" => a.rounds = num(value)? as u8,
                "apt" => a.top = num(value)? as u8,
                "apso" => {
                    a.measure.soft = match value {
                        "0" => SoftBits::First,
                        "1" => SoftBits::Amplitude,
                        "2" => SoftBits::Last,
                        "3" => SoftBits::AmplitudeThenFirst,
                        _ => return Err("apso is 0, 1, 2 or 3"),
                    }
                }
                "aptot" => a.measure.total = num(value)? != 0.0,
                "apsub" => a.measure.subtract = num(value)? != 0.0,
                "apq" => a.rules[Kind::Qso.index()].max_rank = num(value)? as u16,
                "apmp" => a.max_purity = num(value)?,
                "aptr" => {
                    a.measure.trace = match value {
                        "0" => Trace::Rounds,
                        "1" => Trace::Agreement,
                        "2" => Trace::Purity,
                        _ => return Err("aptr is 0, 1 or 2"),
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(true)
}

/// One hypothesis: payload bits fixed (`mask`) to `value` (77 bits, low
/// end).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hyp {
    pub kind: Kind,
    pub mask: u128,
    pub value: u128,
}

const C28_MASK: u128 = 0x0fff_ffff;
/// `c28 r1` of the first field, of the second, and `i3`.
const FIRST: u128 = (C28_MASK << 49) | (1 << 48);
const SECOND: u128 = (C28_MASK << 20) | (1 << 19);
const I3: u128 = 7;

impl Hyp {
    /// First field `a` (and second `b`), `r1` 0, `i3` 1.
    pub fn fields(kind: Kind, a: u32, b: Option<u32>) -> Hyp {
        let mut mask = FIRST | I3;
        let mut value = (u128::from(a) << 49) | 1;
        if let Some(b) = b {
            mask |= SECOND;
            value |= u128::from(b) << 20;
        }
        Hyp { kind, mask, value }
    }

    /// Whether `payload` keeps the fixed bits.
    pub fn keeps(&self, payload: u128) -> bool {
        (payload ^ self.value) & self.mask == 0
    }

    /// Payload bit `k` (0 = first) fixed: `Some(bit)`.
    #[inline]
    fn fixed(&self, k: usize) -> Option<bool> {
        let s = 76 - k;
        ((self.mask >> s) & 1 == 1).then_some((self.value >> s) & 1 == 1)
    }

    /// Agreement of the fixed bits with `llr` (positive favours 0): the sum
    /// of the signed soft values over that of their magnitudes, −1 to 1.
    pub fn agreement(&self, llr: &[f32; N]) -> f32 {
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for (k, &l) in llr.iter().take(77).enumerate() {
            if let Some(one) = self.fixed(k) {
                num += if one { -l } else { l };
                den += if l < 0.0 { -l } else { l };
            }
        }
        if den > 0.0 {
            num / den
        } else {
            0.0
        }
    }

    /// Fixed bits whose hard decision in `llr` differs (a soft bit of 0
    /// decided 0).
    pub fn disagreements(&self, llr: &[f32; N]) -> u32 {
        let mut d = 0;
        for (k, &l) in llr.iter().take(77).enumerate() {
            if let Some(one) = self.fixed(k) {
                d += u32::from(one != (l < 0.0));
            }
        }
        d
    }

    /// `llr` with the fixed bits set to ±`level`, into `out`.
    pub fn apply(&self, llr: &[f32; N], level: f32, out: &mut [f32; N]) {
        *out = *llr;
        for (k, o) in out.iter_mut().take(77).enumerate() {
            if let Some(one) = self.fixed(k) {
                *o = if one { -level } else { level };
            }
        }
    }
}

/// The share of the 58 data symbols whose hard decision (the three soft
/// bits' signs) is the commonest one: about 1/8 to 1/4 for a message or
/// noise, near 1 where one tone holds a steady carrier.
pub fn tone_purity(llr: &[f32; N]) -> f32 {
    let mut count = [0u8; 8];
    for s in llr.chunks_exact(3) {
        let v = (usize::from(s[0] < 0.0) << 2)
            | (usize::from(s[1] < 0.0) << 1)
            | usize::from(s[2] < 0.0);
        count[v] += 1;
    }
    let mut most = 0;
    for &c in &count {
        most = most.max(c);
    }
    f32::from(most) / 58.0
}

/// The mean magnitude of `llr`.
pub fn mean_magnitude(llr: &[f32; N]) -> f32 {
    let mut s = 0.0f32;
    for &l in llr {
        s += if l < 0.0 { -l } else { l };
    }
    s / N as f32
}

/// The whole-message hypotheses of a QSO (own, other): their payloads.
pub fn full_payloads(own: u32, other: u32) -> [u128; 3] {
    let base = (u128::from(own) << 49) | (u128::from(other) << 20) | 1;
    // `g15` of `RRR`, `RR73` (sent as the locator RR73) and `73`.
    [MAXGRID4 + 2, 32_373, MAXGRID4 + 4].map(|g| base | (u128::from(g) << 3))
}

/// Codeword distance of `payload` from `llr`'s hard decisions over all 174
/// bits (a soft bit of exactly 0 decided 0).
pub fn full_distance(llr: &[f32; N], payload: u128) -> u32 {
    let p = Payload::from_bits(payload).unwrap_or(Payload::ZERO);
    let cw = ldpc::encode(crc::append_crc(&p));
    let mut d = 0;
    for (i, &l) in llr.iter().enumerate() {
        d += u32::from(cw.bit(i) != u8::from(l < 0.0));
    }
    d
}

/// Whether a decoded payload may be an a-priori decode: a plain standard
/// message ([`Payload::is_plain_standard`]: `i3` 1, no hashed call, no
/// `/R`), not `R` with a grid, that unpacks.
pub fn plain_message(p: &Payload) -> bool {
    let bits = p.bits();
    let r_grid = (bits >> 18) & 1 == 1 && ((bits >> 3) & 0x7fff) < u128::from(MAXGRID4);
    p.is_plain_standard() && !r_grid && unpack(p, &mut NoHashes).is_ok()
}

/// A codeword's payload if it is a decode of `hyp` before the distance
/// test: not zero, CRC holding, keeping the fixed bits, a plain standard
/// message ([`plain_message`]).
pub fn admissible(a91: u128, hyp: &Hyp) -> Option<Payload> {
    if a91 == 0 || !crc::check(a91) {
        return None;
    }
    let p = Payload::from_bits(a91 >> 14)?;
    if !hyp.keeps(p.bits()) || !plain_message(&p) {
        return None;
    }
    Some(p)
}

impl Found {
    /// The distance a limit is tested against.
    pub fn tested(&self, total: bool) -> u32 {
        if total {
            self.distance + self.known
        } else {
            self.distance
        }
    }
}

/// What a kind found on a candidate: the best (least-distance) admissible
/// codeword over its hypotheses.
#[derive(Debug, Clone, Copy)]
pub struct Found {
    pub kind: Kind,
    pub payload: Payload,
    pub distance: u32,
    /// Fixed bits whose hard decision differs ([`Hyp::disagreements`]); 0
    /// for a whole message, whose `distance` is over all 174 bits.
    pub known: u32,
    /// Belief propagation's rounds (0: OSD-1's codeword or a whole
    /// message).
    pub rounds: u8,
    /// The hypothesis's agreement ([`Hyp::agreement`]; 1 for a whole
    /// message).
    pub agree: f32,
    /// Whether belief propagation found it (not OSD-1; measurement).
    #[cfg_attr(not(feature = "profile"), allow(dead_code))]
    pub bp: bool,
}

/// The pair hypotheses to try: the `top` best agreeing at or above
/// `min_agree`, best first (ties to the earlier pair), into `out`; returns
/// how many.
pub fn best_pairs(
    llr: &[f32; N],
    pairs: &[[u32; 2]],
    top: usize,
    min_agree: f32,
    out: &mut [(f32, Hyp); 8],
) -> usize {
    let top = top.min(out.len());
    let mut n = 0;
    for &[a, b] in pairs {
        let h = Hyp::fields(Kind::Pair, a, Some(b));
        let g = h.agreement(llr);
        if g < min_agree {
            continue;
        }
        // Insert into the sorted top list.
        let mut at = n;
        while at > 0 && out[at - 1].0 < g {
            at -= 1;
        }
        if at >= top {
            continue;
        }
        let end = if n < top { n } else { top - 1 };
        let mut j = end;
        while j > at {
            out[j] = out[j - 1];
            j -= 1;
        }
        out[at] = (g, h);
        if n < top {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::apriori::{ApConfig, DecodeHints, CQ_C28};
    use crate::message::pack;

    fn call(text: &str) -> Option<u32> {
        DecodeHints::call(text)
    }

    #[test]
    fn fields_match_packed_messages() {
        let own = call("K1ABC").unwrap();
        let other = call("W9XYZ").unwrap();
        for (i, t) in ["K1ABC W9XYZ RRR", "K1ABC W9XYZ RR73", "K1ABC W9XYZ 73"]
            .iter()
            .enumerate()
        {
            let p = pack(t, &mut NoHashes).unwrap();
            assert_eq!(full_payloads(own, other)[i], p.bits(), "{t}");
            assert!(Hyp::fields(Kind::Qso, own, Some(other)).keeps(p.bits()));
            assert!(Hyp::fields(Kind::Own, own, None).keeps(p.bits()));
            assert!(!Hyp::fields(Kind::Cq, CQ_C28, None).keeps(p.bits()));
        }
        let p = pack("CQ W9XYZ EN37", &mut NoHashes).unwrap();
        assert!(Hyp::fields(Kind::Cq, CQ_C28, None).keeps(p.bits()));
        assert!(Hyp::fields(Kind::Pair, CQ_C28, Some(other)).keeps(p.bits()));
        assert!(call("K1ABC/P").is_none());
    }

    #[test]
    fn best_pairs_keeps_the_top() {
        let mut llr = [1.0f32; N];
        let a = call("K1ABC").unwrap();
        let b = call("W9XYZ").unwrap();
        let p = Payload::from_bits(Hyp::fields(Kind::Pair, a, Some(b)).value).unwrap();
        for (k, l) in llr.iter_mut().take(77).enumerate() {
            *l = if p.bit(k) == 1 { -1.0 } else { 1.0 };
        }
        let pairs = [[b, a], [a, b], [CQ_C28, a]];
        let mut out = [(
            0.0,
            Hyp {
                kind: Kind::Pair,
                mask: 0,
                value: 0,
            },
        ); 8];
        let n = best_pairs(&llr, &pairs, 2, -1.0, &mut out);
        assert_eq!(n, 2);
        assert_eq!(out[0].1, Hyp::fields(Kind::Pair, a, Some(b)));
        assert!(out[0].0 > out[1].0);
        // A minimum above every pair's agreement but the matching one's.
        let n = best_pairs(&llr, &pairs, 2, 0.99, &mut out);
        assert_eq!(n, 1);
        assert_eq!(out[0].1, Hyp::fields(Kind::Pair, a, Some(b)));
        // Never more than asked for, nor than the output holds.
        assert_eq!(best_pairs(&llr, &pairs, 1, -1.0, &mut out), 1);
        assert_eq!(best_pairs(&llr, &pairs, 99, -1.0, &mut out), 3);
        assert_eq!(best_pairs(&llr, &[], 2, -1.0, &mut out), 0);
    }

    /// Soft bits whose hard decisions are `payload`'s codeword, each of
    /// magnitude `m` (positive favours 0).
    fn codeword_llr(payload: u128, m: f32) -> [f32; N] {
        let cw = ldpc::encode(crc::append_crc(&Payload::from_bits(payload).unwrap()));
        let mut llr = [0.0f32; N];
        for (i, l) in llr.iter_mut().enumerate() {
            *l = if cw.bit(i) == 1 { -m } else { m };
        }
        llr
    }

    fn packed(text: &str) -> u128 {
        pack(text, &mut NoHashes).unwrap().bits()
    }

    #[test]
    fn fixed_bits_count_and_place() {
        let (a, b) = (call("K1ABC").unwrap(), 12_345);
        // c28 r1 per call, i3: 32 and 61 bits.
        assert_eq!(Hyp::fields(Kind::Cq, a, None).mask.count_ones(), 32);
        assert_eq!(Hyp::fields(Kind::Qso, a, Some(b)).mask.count_ones(), 61);
        let h = Hyp::fields(Kind::Qso, a, Some(b));
        // r1 of both fields 0, i3 1; R1, g15 and the report free.
        assert_eq!(h.value & !h.mask, 0);
        assert_eq!(h.value & I3, 1);
        assert_eq!(h.mask & (1 << 18 | 0x7fff << 3), 0);
        assert_eq!(h.fixed(0), Some((a >> 27) & 1 == 1));
        assert_eq!(h.fixed(28), Some(false)); // r1
        assert_eq!(h.fixed(58), None); // R1
        assert_eq!(h.fixed(76), Some(true)); // last bit of i3 = 1
        assert!(h.keeps(h.value | (0x7fff << 3)));
        assert!(!h.keeps(h.value ^ (1 << 20)));
    }

    #[test]
    fn agreement_disagreement_and_apply() {
        let p = packed("K1ABC W9XYZ -11");
        let h = Hyp::fields(Kind::Qso, call("K1ABC").unwrap(), call("W9XYZ"));
        let mut llr = codeword_llr(p, 2.0);
        assert_eq!(h.agreement(&llr), 1.0);
        assert_eq!(h.disagreements(&llr), 0);
        // Flip the soft values of 3 fixed bits (bits 0, 1 and 2, all in the
        // first call): agreement (61 − 2·3)·2 ÷ (61·2).
        for l in llr.iter_mut().take(3) {
            *l = -*l;
        }
        assert_eq!(h.disagreements(&llr), 3);
        assert_eq!(h.agreement(&llr), 55.0 / 61.0);
        // A free bit's soft value changes neither.
        llr[60] = -llr[60];
        assert_eq!(h.disagreements(&llr), 3);
        assert_eq!(h.agreement(&llr), 55.0 / 61.0);
        // A soft value of exactly 0 counts as 0 decided, and weighs nothing.
        llr[3] = 0.0;
        let zero_is_one = h.fixed(3) == Some(true);
        assert_eq!(h.disagreements(&llr), 3 + u32::from(zero_is_one));
        assert_eq!(h.agreement(&llr), 54.0 / 60.0);
        // No fixed bit: agreement 0.
        let none = Hyp {
            kind: Kind::Pair,
            mask: 0,
            value: 0,
        };
        assert_eq!(none.agreement(&llr), 0.0);
        // apply: the fixed bits at ±level, the rest untouched.
        let mut out = [0.0f32; N];
        h.apply(&llr, 9.0, &mut out);
        for k in 0..N {
            match (k < 77).then(|| h.fixed(k)).flatten() {
                Some(one) => assert_eq!(out[k], if one { -9.0 } else { 9.0 }, "{k}"),
                None => assert_eq!(out[k].to_bits(), llr[k].to_bits(), "{k}"),
            }
        }
        assert_eq!(h.agreement(&out), 1.0);
    }

    #[test]
    fn tone_purity_and_mean_magnitude() {
        // Every symbol tone 5 (bits 1 0 1): purity 1.
        let mut llr = [0.0f32; N];
        for s in llr.chunks_exact_mut(3) {
            s.copy_from_slice(&[-1.0, 1.0, -0.5]);
        }
        assert_eq!(tone_purity(&llr), 1.0);
        assert_eq!(mean_magnitude(&llr), 2.5 / 3.0);
        // Tones 0..8 in turn: the commonest (0 and 1) 8 of 58 symbols.
        for (j, s) in llr.chunks_exact_mut(3).enumerate() {
            let t = j % 8;
            for (b, x) in s.iter_mut().enumerate() {
                *x = if (t >> (2 - b)) & 1 == 1 { -1.0 } else { 1.0 };
            }
        }
        assert_eq!(tone_purity(&llr), 8.0 / 58.0);
        assert_eq!(mean_magnitude(&llr), 1.0);
        // A message: well below the host's limit of 0.5.
        let m = tone_purity(&codeword_llr(packed("K1ABC W9XYZ -11"), 1.0));
        assert!(m < ApConfig::HOST.max_purity, "{m}");
    }

    #[test]
    fn full_distance_is_over_all_174_bits() {
        let own = call("K1ABC").unwrap();
        let other = call("W9XYZ").unwrap();
        let fulls = full_payloads(own, other);
        let mut llr = codeword_llr(fulls[1], 1.5);
        assert_eq!(full_distance(&llr, fulls[1]), 0);
        // Flipped bits count wherever they are: payload, CRC, parity.
        for k in [0, 76, 80, 90, 91, 173] {
            llr[k] = -llr[k];
        }
        assert_eq!(full_distance(&llr, fulls[1]), 6);
        // The other whole messages differ from it in more bits.
        for p in [fulls[0], fulls[2]] {
            assert!(full_distance(&llr, p) > 6);
        }
        // A payload past 77 bits is the zero codeword's distance.
        let zero = full_distance(&llr, 0);
        assert_eq!(full_distance(&llr, u128::MAX), zero);
    }

    #[test]
    fn admissible_needs_crc_fixed_bits_and_an_unpack() {
        let p = Payload::from_bits(packed("K1ABC W9XYZ -11")).unwrap();
        let a91 = crc::append_crc(&p);
        let own = call("K1ABC").unwrap();
        let qso = Hyp::fields(Kind::Qso, own, call("W9XYZ"));
        assert_eq!(admissible(a91, &qso), Some(p));
        assert_eq!(admissible(a91, &Hyp::fields(Kind::Own, own, None)), Some(p));
        // Not the hypothesis's calls, a CRC error, the zero word.
        assert_eq!(admissible(a91, &Hyp::fields(Kind::Cq, CQ_C28, None)), None);
        assert_eq!(admissible(a91 ^ 1, &qso), None);
        assert_eq!(admissible(0, &Hyp::fields(Kind::Cq, 0, None)), None);
        // Free text keeps no call field.
        let t = Payload::from_bits(packed("TNX BOB 73 GL")).unwrap();
        assert_eq!(admissible(crc::append_crc(&t), &qso), None);
    }

    #[test]
    fn admissible_needs_a_plain_standard_message() {
        // A hashed call, a `/R` call and `R` with a grid: each keeps the
        // hypothesis's fixed bits, passes the CRC and unpacks, and none is
        // admissible.
        let cq = Hyp::fields(Kind::Cq, CQ_C28, None);
        let own = Hyp::fields(Kind::Own, call("K1ABC").unwrap(), None);
        let hashed = {
            // `CQ K1ABC FN42` with its second call field in the hash range.
            let p = packed("CQ K1ABC FN42");
            let c28 = u128::from(crate::message::NTOKENS) + 12_345;
            (p & !(C28_MASK << 20)) | (c28 << 20)
        };
        for (text, bits, hyp) in [
            ("CQ <...> FN42", hashed, cq),
            ("CQ K1ABC/R FN42", packed("CQ K1ABC/R FN42"), cq),
            ("K1ABC W9XYZ R FN42", packed("K1ABC W9XYZ R FN42"), own),
        ] {
            let p = Payload::from_bits(bits).unwrap();
            let m = unpack(&p, &mut NoHashes).unwrap();
            let shown = m.as_str();
            assert_eq!(shown, text);
            assert!(hyp.keeps(bits), "{text}");
            assert!(!plain_message(&p), "{text}");
            assert_eq!(admissible(crc::append_crc(&p), &hyp), None, "{text}");
        }
        // The plain forms are.
        for (text, hyp) in [
            ("CQ K1ABC FN42", cq),
            ("K1ABC W9XYZ FN42", own),
            ("K1ABC W9XYZ R-11", own),
            ("K1ABC W9XYZ RR73", own),
        ] {
            let p = Payload::from_bits(packed(text)).unwrap();
            assert_eq!(admissible(crc::append_crc(&p), &hyp), Some(p), "{text}");
        }
    }

    #[test]
    fn tested_distance_adds_the_disagreements_when_total() {
        let f = Found {
            kind: Kind::Qso,
            payload: Payload::ZERO,
            distance: 30,
            known: 7,
            rounds: 0,
            agree: 0.5,
            bp: false,
        };
        assert_eq!(f.tested(false), 30);
        assert_eq!(f.tested(true), 37);
    }
}
