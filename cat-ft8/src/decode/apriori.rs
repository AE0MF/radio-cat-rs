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

//! A-priori decoding: hypotheses about a failed candidate's payload taken
//! from the published message format and the caller's hints, tried before
//! the candidate is given up. The idea is that of Franke, Somerville and
//! Taylor, "The FT4 and FT8 Communication Protocols", QEX, July/August
//! 2020, section 6, "Symbol Detection and Decoding"; the kinds' tests and
//! limits here are this crate's own, chosen on development data and
//! accepted on fresh data (ADR 0024, amendment of 2026-12-23, which gives
//! the measured gains and false-decode rates).
//!
//! A standard message (`i3` 1) is `c28 r1 c28 r1 R1 g15 i3`. A hypothesis
//! fixes some of its 77 bits: CQ in the first call field, the caller's
//! own call there, the caller's own and other call (the QSO), a call pair
//! from recent decodes, or a whole message of the QSO ([`Kind`]). The
//! fixed bits' soft values are set to a multiple of the mean magnitude of
//! the candidate's soft bits, then belief propagation and, on its failure,
//! OSD-1 run on them; a codeword that keeps every fixed bit, passes the
//! CRC, is a plain standard message (no hashed call, no `/R`, not `R` with
//! a grid) and lies within the kind's distance of the hard decisions over
//! all 174 bits is a decode. A whole-message hypothesis needs no search:
//! its codeword's distance is tested; the QSO's two-call search must not
//! find another message nearly as near (within 4 bits; the search runs
//! for this whenever a whole message is within reach, even where
//! [`Kind::Qso`] is not enabled or does not run on the candidate); and
//! with [`ApConfig::HOST`] it must also be nearer the soft bits than every
//! other message of the same two calls ([`ApConfig::full_rival`]). Nothing is tried on a candidate with
//! an erased symbol (outside the audio given). An a-priori decode is
//! listed as a tier-2 decode: it is subtracted before a later pass only
//! once a decode that relies on no hypothesis confirms it.
//!
//! The hints ([`DecodeHints`]) and the settings ([`ApConfig`]) are given
//! to the hinted entry points
//! ([`Decoder::decode_passes_hinted`](super::Decoder::decode_passes_hinted)
//! and the split API's
//! [`Decoder::decode_candidate_hinted`](super::Decoder::decode_candidate_hinted)
//! and
//! [`Decoder::decode_further_passes_hinted`](super::Decoder::decode_further_passes_hinted));
//! a decode without a-priori decoding calls the plain ones, which compile
//! with none of it.
//!
//! `no_std`, no heap: the hints are borrowed from the caller's storage.

use crate::message::{pack, NoHashes, MAXGRID4};
use crate::Error;

/// The number of hypothesis kinds.
pub const KINDS: usize = 5;

/// A hypothesis kind. Its number (1–5) is
/// [`Decode::apriori`](super::Decode::apriori)'s report; the decoder tries
/// [`Kind::Qso`] first, then [`Kind::Full`], [`Kind::Pair`], [`Kind::Own`]
/// and [`Kind::Cq`] (most bits fixed first, the QSO's two calls before its
/// whole messages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    /// A whole message of the QSO: own call, other call and `RRR`, `RR73`
    /// or `73` (77 bits).
    Full = 1,
    /// Own call and other call in the two call fields (61 bits).
    Qso = 2,
    /// A call pair from recent decodes, in the order given (61 bits; the
    /// first may be CQ).
    Pair = 3,
    /// The own call in the first call field (32 bits).
    Own = 4,
    /// CQ in the first call field (32 bits).
    Cq = 5,
}

impl Kind {
    /// Every kind, by number.
    pub const ALL: [Kind; KINDS] = [Kind::Full, Kind::Qso, Kind::Pair, Kind::Own, Kind::Cq];

    /// The order the decoder tries them in.
    pub(crate) const TRIED: [Kind; KINDS] =
        [Kind::Qso, Kind::Full, Kind::Pair, Kind::Own, Kind::Cq];

    /// The kind's number (1–5).
    pub const fn number(self) -> u8 {
        self as u8
    }

    /// The kind of number `n` (`None` for any other number, 0 included).
    pub const fn from_number(n: u8) -> Option<Kind> {
        match n {
            1 => Some(Kind::Full),
            2 => Some(Kind::Qso),
            3 => Some(Kind::Pair),
            4 => Some(Kind::Own),
            5 => Some(Kind::Cq),
            _ => None,
        }
    }

    /// The kind's short name: `full`, `qso`, `pair`, `own` or `cq`.
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Full => "full",
            Kind::Qso => "qso",
            Kind::Pair => "pair",
            Kind::Own => "own",
            Kind::Cq => "cq",
        }
    }

    /// The kind's bit in [`DecodeHints::kinds`]: bit `number − 1`.
    pub const fn bit(self) -> u8 {
        1 << (self as u8 - 1)
    }

    /// The kind's position in [`ApConfig::rules`] (`number − 1`).
    pub(crate) const fn index(self) -> usize {
        self as usize - 1
    }
}

/// `c28` of a plain `CQ`.
pub const CQ_C28: u32 = 2;

/// The first value beyond a 28-bit `c28` field: hint calls at or above it
/// are ignored ([`DecodeHints`]).
pub const C28_END: u32 = 1 << 28;

/// Hints for a-priori decoding: what the caller knows of the messages it
/// may receive. Borrowed for one decode. A kind runs only if it is enabled
/// and the hints it needs are given (own and other call for
/// [`Kind::Full`] and [`Kind::Qso`], the own call for [`Kind::Own`], a
/// pair for [`Kind::Pair`]). A call of [`C28_END`] or more, which no
/// 28-bit field holds, is not a hint: an own or other call that large is
/// as if not given, and a pair with one is left out.
#[derive(Debug, Clone, Copy, Default)]
pub struct DecodeHints<'h> {
    /// The kinds the caller enables: [`Kind::bit`] of each
    /// ([`DecodeHints::PARTY`], [`DecodeHints::MONITOR`]).
    pub kinds: u8,
    /// The caller's own call (`c28` of a plain standard call,
    /// [`DecodeHints::call`]).
    pub own: Option<u32>,
    /// The other station of the caller's QSO (as `own`).
    pub other: Option<u32>,
    /// Call pairs from recent decodes, `[first field, second field]` as
    /// they would be sent (the first may be [`CQ_C28`]).
    pub pairs: &'h [[u32; 2]],
}

impl DecodeHints<'_> {
    /// Every kind: a station party to a QSO.
    pub const PARTY: u8 = (1 << KINDS) - 1;
    /// [`Kind::Pair`] and [`Kind::Cq`]: a station only monitoring.
    pub const MONITOR: u8 = Kind::Pair.bit() | Kind::Cq.bit();

    /// The `c28` of a plain standard call (no prefix or suffix, not hashed)
    /// given alone; `None` for any other text, text with spaces included.
    pub fn call(text: &str) -> Option<u32> {
        let t = text.as_bytes();
        if t.is_empty() || t.len() > 16 || t.iter().any(|b| !b.is_ascii_alphanumeric()) {
            return None;
        }
        let mut buf = [0u8; 19];
        buf[..3].copy_from_slice(b"CQ ");
        buf[3..3 + t.len()].copy_from_slice(t);
        let s = core::str::from_utf8(&buf[..3 + t.len()]).ok()?;
        let p = pack(s, &mut NoHashes).ok()?;
        // `CQ CALL`: a plain standard message with the blank third field.
        if !p.is_plain_standard() || (p.bits() >> 3) & 0xffff != u128::from(MAXGRID4 + 1) {
            return None;
        }
        Some(((p.bits() >> 20) & 0x0fff_ffff) as u32)
    }

    /// Whether kind `k` is enabled.
    pub fn enabled(&self, k: Kind) -> bool {
        self.kinds & k.bit() != 0
    }

    /// The own call, if given and within 28 bits.
    pub(crate) fn own_call(&self) -> Option<u32> {
        self.own.filter(|&c| c < C28_END)
    }

    /// The other call, if given and within 28 bits.
    pub(crate) fn other_call(&self) -> Option<u32> {
        self.other.filter(|&c| c < C28_END)
    }

    /// Whether a pair's calls are both within 28 bits.
    pub(crate) fn pair_in_range(pair: &[u32; 2]) -> bool {
        pair[0] < C28_END && pair[1] < C28_END
    }

    /// Whether kind `k` is enabled and has the hints it needs.
    pub(crate) fn usable(&self, k: Kind) -> bool {
        self.enabled(k)
            && match k {
                Kind::Full | Kind::Qso => self.own_call().is_some() && self.other_call().is_some(),
                Kind::Own => self.own_call().is_some(),
                Kind::Pair => self.pairs.iter().any(Self::pair_in_range),
                Kind::Cq => true,
            }
    }
}

/// One kind's settings ([`ApConfig::rules`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KindRule {
    /// The largest distance of a decode from the hard decisions, over all
    /// 174 bits.
    pub limit: u8,
    /// The kind runs on failed candidates of rank below this in each pass.
    pub max_rank: u16,
    /// Least agreement of a hypothesis's fixed bits with the soft bits (−1
    /// to 1) for it to be tried (not used by [`Kind::Full`]).
    pub min_agree: f32,
    /// Least candidate sync score.
    pub min_score: i32,
}

/// [`ApConfig::HOST`]'s rival margin of a whole message
/// ([`ApConfig::full_rival`]), in mean magnitudes of the soft bits: on the
/// development data every margin from 0 to 12 left no false decode, and 0
/// kept the most.
const FULL_RIVAL_HOST: f32 = 0.0;

/// A-priori decoding's settings, given with the hints to the hinted entry
/// points. [`ApConfig::HOST`] is the setting the host presets were
/// measured and accepted with (ADR 0024, amendment of 2026-12-23).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApConfig {
    /// Each kind's rule, by [`Kind`] number − 1.
    pub rules: [KindRule; KINDS],
    /// Fixed bits' soft value, as a multiple of the mean magnitude of the
    /// candidate's soft bits.
    pub scale: f32,
    /// Belief propagation's rounds on a hypothesis.
    pub rounds: u8,
    /// Pair hypotheses tried per candidate (the best agreeing, at most 8).
    pub top: u8,
    /// Largest tone purity a candidate may have for any hypothesis to be
    /// tried: the share of the 58 data symbols whose hard-decided tone is
    /// the commonest one (1 or more: no test).
    pub max_purity: f32,
    /// The whole-message kind's rival check: a whole message is a decode
    /// only if every other message of the same two calls is farther from
    /// the soft bits, in soft distance, by more than this multiple of their
    /// mean magnitude (`None`: no check).
    pub full_rival: Option<f32>,
}

impl ApConfig {
    /// The host presets' a-priori decoding: on failed candidates of rank
    /// below 10 (the two-call kind [`Kind::Qso`]: below 20) whose tone
    /// purity is at most 0.5; the fixed bits at ±3 × the mean magnitude of
    /// the second attempt's (tone-amplitude) soft bits, then 30 rounds of
    /// belief propagation and OSD-1; each kind's distance over all 174
    /// bits at most 44 ([`Kind::Full`]), 46 ([`Kind::Qso`]), 44
    /// ([`Kind::Pair`]), 36 ([`Kind::Own`]) and 37 ([`Kind::Cq`]);
    /// agreement at least 0.4 (pairs: 0.7, the best 2); a sync score of at
    /// least 3 700 for [`Kind::Own`] and [`Kind::Cq`]; a whole message only
    /// if its soft distance is less than that of every other message of
    /// its two calls (margin 0). A decode is not subtracted before it is
    /// confirmed.
    pub const HOST: ApConfig = ApConfig {
        rules: [
            KindRule {
                limit: 44,
                max_rank: 10,
                min_agree: 0.4,
                min_score: i32::MIN,
            },
            KindRule {
                limit: 46,
                max_rank: 20,
                min_agree: 0.4,
                min_score: i32::MIN,
            },
            KindRule {
                limit: 44,
                max_rank: 10,
                min_agree: 0.7,
                min_score: i32::MIN,
            },
            KindRule {
                limit: 36,
                max_rank: 10,
                min_agree: 0.4,
                min_score: 3_700,
            },
            KindRule {
                limit: 37,
                max_rank: 10,
                min_agree: 0.4,
                min_score: 3_700,
            },
        ],
        scale: 3.0,
        rounds: 30,
        top: 2,
        max_purity: 0.5,
        full_rival: Some(FULL_RIVAL_HOST),
    };

    /// The largest [`KindRule::limit`] [`ApConfig::check`] accepts: half
    /// the 174-bit codeword.
    pub const MAX_LIMIT: u8 = 87;
    /// The largest [`ApConfig::scale`] [`ApConfig::check`] accepts.
    pub const MAX_SCALE: f32 = 100.0;
    /// The most pair hypotheses tried per candidate ([`ApConfig::top`]).
    pub const MAX_TOP: u8 = 8;

    /// [`Error::InvalidConfig`] unless every setting is in range: each
    /// kind's limit at most [`ApConfig::MAX_LIMIT`] and least agreement
    /// from −1 to 1; the scale above 0 and at most
    /// [`ApConfig::MAX_SCALE`]; at least one round; 1 to
    /// [`ApConfig::MAX_TOP`] pairs; a purity limit of 0 or more; a rival
    /// margin, if any, finite and 0 or more. NaN is out of range
    /// everywhere. The hinted entry points run no a-priori decoding with
    /// settings that fail this (their result is then the plain entry
    /// point's).
    pub fn check(&self) -> Result<(), Error> {
        let rules_ok = self
            .rules
            .iter()
            .all(|r| r.limit <= Self::MAX_LIMIT && (-1.0..=1.0).contains(&r.min_agree));
        // Each comparison is false for NaN.
        let scale_ok = self.scale > 0.0 && self.scale <= Self::MAX_SCALE;
        let top_ok = (1..=Self::MAX_TOP).contains(&self.top);
        let purity_ok = self.max_purity >= 0.0;
        let rival_ok = match self.full_rival {
            None => true,
            Some(x) => (0.0..=f32::MAX).contains(&x),
        };
        if rules_ok && scale_ok && self.rounds >= 1 && top_ok && purity_ok && rival_ok {
            Ok(())
        } else {
            Err(Error::InvalidConfig)
        }
    }

    /// Kind `k`'s rule.
    pub const fn rule(&self, k: Kind) -> &KindRule {
        &self.rules[k.index()]
    }

    /// The rank below which a failed candidate may run any kind `hints`
    /// can use (0: none).
    pub(crate) fn rank_limit(&self, hints: &DecodeHints<'_>) -> usize {
        let mut r = 0;
        for k in Kind::ALL {
            if hints.usable(k) {
                r = r.max(usize::from(self.rule(k).max_rank));
            }
        }
        r
    }

    /// A starting point for measurement: `limits` on candidates of rank
    /// below `max_rank` (every kind), no agreement, purity, score or rival
    /// test (with `Measure::START`, the first attempt's soft bits and the
    /// distance over the bits not fixed).
    #[cfg(feature = "profile")]
    #[doc(hidden)]
    pub const fn new(max_rank: u16, limits: [u8; KINDS]) -> Self {
        const fn rule(limit: u8, max_rank: u16) -> KindRule {
            KindRule {
                limit,
                max_rank,
                min_agree: -1.0,
                min_score: i32::MIN,
            }
        }
        ApConfig {
            rules: [
                rule(limits[0], max_rank),
                rule(limits[1], max_rank),
                rule(limits[2], max_rank),
                rule(limits[3], max_rank),
                rule(limits[4], max_rank),
            ],
            scale: 3.0,
            rounds: 30,
            top: 2,
            max_purity: 2.0,
            full_rival: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_numbers_names_and_bits() {
        for (i, k) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(k.number()), i + 1);
            assert_eq!(Kind::from_number(k.number()), Some(k));
            assert_eq!(k.index(), i);
            assert_eq!(k.bit(), 1 << i);
        }
        assert_eq!(Kind::from_number(0), None);
        assert_eq!(Kind::from_number(6), None);
        assert_eq!(
            Kind::ALL.map(Kind::name),
            ["full", "qso", "pair", "own", "cq"]
        );
        let mut tried = Kind::TRIED;
        tried.sort_by_key(|k| k.number());
        assert_eq!(tried, Kind::ALL);
        assert_eq!(DecodeHints::PARTY, 0b11111);
        assert_eq!(DecodeHints::MONITOR, 0b10100);
    }

    #[test]
    fn calls_are_plain_standard_calls_alone() {
        let k = DecodeHints::call("K1ABC").unwrap();
        let p = pack("K1ABC W9XYZ EN37", &mut NoHashes).unwrap().bits();
        assert_eq!(u128::from(k), (p >> 49) & 0x0fff_ffff);
        assert!(k < 1 << 28);
        assert_ne!(k, CQ_C28);
        for bad in [
            "",
            "CQ",
            "K1ABC/P",
            "K1ABC/R",
            "<K1ABC>",
            "TOOLONGTOOLONGCALL",
            "K1 ABC",
            "K1ABC FN42",
            "DX K1ABC",
            "K1ABC -05",
            "K1ABC ",
            "RRR",
            "73",
        ] {
            assert!(DecodeHints::call(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn enabled_and_usable_kinds() {
        let a = DecodeHints::call("K1ABC");
        let pairs = [[CQ_C28, a.unwrap()]];
        let mon = DecodeHints {
            kinds: DecodeHints::MONITOR,
            ..DecodeHints::default()
        };
        assert!(mon.enabled(Kind::Pair) && mon.enabled(Kind::Cq));
        assert!(!mon.enabled(Kind::Full) && !mon.enabled(Kind::Qso) && !mon.enabled(Kind::Own));
        // No pair given: the pair kind cannot run.
        assert!(!mon.usable(Kind::Pair) && mon.usable(Kind::Cq));
        let party = DecodeHints {
            kinds: DecodeHints::PARTY,
            own: a,
            other: None,
            pairs: &pairs,
        };
        assert!(party.usable(Kind::Own) && party.usable(Kind::Pair));
        assert!(!party.usable(Kind::Qso) && !party.usable(Kind::Full));
        // The rank limit is that of the kinds that can run.
        let h = ApConfig::HOST;
        assert_eq!(h.rank_limit(&mon), 10);
        assert_eq!(h.rank_limit(&party), 10);
        let qso = DecodeHints {
            other: DecodeHints::call("W9XYZ"),
            ..party
        };
        assert_eq!(h.rank_limit(&qso), 20);
        assert_eq!(h.rank_limit(&DecodeHints::default()), 0);
    }

    #[test]
    fn calls_beyond_28_bits_are_not_hints() {
        let a = DecodeHints::call("K1ABC").unwrap();
        let b = DecodeHints::call("W9XYZ").unwrap();
        let too_big = [C28_END, C28_END + a, u32::MAX];
        for big in too_big {
            let pairs = [[big, b], [a, big]];
            let h = DecodeHints {
                kinds: DecodeHints::PARTY,
                own: Some(big),
                other: Some(b),
                pairs: &pairs,
            };
            assert!(!h.usable(Kind::Own) && !h.usable(Kind::Qso) && !h.usable(Kind::Full));
            assert!(!h.usable(Kind::Pair) && h.usable(Kind::Cq));
            let h = DecodeHints {
                own: Some(a),
                other: Some(big),
                ..h
            };
            assert!(h.usable(Kind::Own) && !h.usable(Kind::Qso) && !h.usable(Kind::Full));
        }
        let h = DecodeHints {
            kinds: DecodeHints::PARTY,
            own: Some(C28_END - 1),
            other: Some(0),
            pairs: &[[C28_END - 1, 0]],
        };
        assert!(h.usable(Kind::Qso) && h.usable(Kind::Pair));
    }

    #[test]
    fn host_settings() {
        let h = ApConfig::HOST;
        assert_eq!(h.rules.map(|r| r.limit), [44, 46, 44, 36, 37]);
        assert_eq!(h.rules.map(|r| r.max_rank), [10, 20, 10, 10, 10]);
        assert_eq!(h.rules.map(|r| r.min_agree), [0.4, 0.4, 0.7, 0.4, 0.4]);
        assert_eq!(
            h.rules.map(|r| r.min_score),
            [i32::MIN, i32::MIN, i32::MIN, 3_700, 3_700]
        );
        assert_eq!(h.rule(Kind::Own).min_score, 3_700);
        assert_eq!((h.scale, h.max_purity, h.top, h.rounds), (3.0, 0.5, 2, 30));
        assert_eq!(h.full_rival, Some(FULL_RIVAL_HOST));
        assert_eq!(h.check(), Ok(()));
    }

    #[test]
    fn settings_out_of_range_fail_the_check() {
        let h = ApConfig::HOST;
        let bad: [fn(&mut ApConfig); 17] = [
            |a| a.rules[0].limit = ApConfig::MAX_LIMIT + 1,
            |a| a.rules[4].limit = 255,
            |a| a.rules[1].min_agree = 1.01,
            |a| a.rules[2].min_agree = -1.01,
            |a| a.rules[3].min_agree = f32::NAN,
            |a| a.scale = 0.0,
            |a| a.scale = -3.0,
            |a| a.scale = ApConfig::MAX_SCALE * 1.01,
            |a| a.scale = f32::NAN,
            |a| a.rounds = 0,
            |a| a.top = 0,
            |a| a.top = ApConfig::MAX_TOP + 1,
            |a| a.max_purity = -0.1,
            |a| a.max_purity = f32::NAN,
            |a| a.full_rival = Some(-0.5),
            |a| a.full_rival = Some(f32::INFINITY),
            |a| a.full_rival = Some(f32::NAN),
        ];
        for (i, f) in bad.iter().enumerate() {
            let mut a = h;
            f(&mut a);
            assert_eq!(a.check(), Err(Error::InvalidConfig), "{i}: {a:?}");
        }
        // The edges of each range pass.
        let good: [fn(&mut ApConfig); 9] = [
            |a| a.rules[0].limit = ApConfig::MAX_LIMIT,
            |a| a.rules[1].min_agree = 1.0,
            |a| a.rules[2].min_agree = -1.0,
            |a| a.scale = ApConfig::MAX_SCALE,
            |a| a.rounds = 1,
            |a| a.top = ApConfig::MAX_TOP,
            |a| a.max_purity = 0.0,
            |a| a.max_purity = f32::INFINITY,
            |a| a.full_rival = None,
        ];
        for (i, f) in good.iter().enumerate() {
            let mut a = h;
            f(&mut a);
            assert_eq!(a.check(), Ok(()), "{i}: {a:?}");
        }
    }
}
