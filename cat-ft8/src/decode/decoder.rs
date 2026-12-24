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

//! The decoder (ADR 0024, amendment "single-pass decoder"): configuration,
//! the borrowed workspace, the split API and the merge.
//!
//! A slot is decoded in three steps, which [`Decoder::decode`] runs in
//! order on one thread:
//!
//! 1. [`Decoder::find_candidates`] searches the spectrogram for sync
//!    candidates and lists them in a fixed order (score descending, then
//!    start row, then base bin).
//! 2. [`Decoder::decode_candidate`] decodes one candidate. It takes
//!    `&self` and a [`CandidateScratch`] that it fully re-initialises, so
//!    it is a pure function of the workspace and the candidate index:
//!    callers may run candidates on any number of threads, one scratch
//!    each, in any order. [`Decoder::decode_candidate_with_audio`] does
//!    the same with the slot's audio, which the multi-symbol attempt
//!    ([`DecodeConfig::multi_symbol`]) needs.
//! 3. [`DecodeList::push`] takes the results in candidate-index order (an
//!    index out of order is an error): failures are counted, a payload
//!    already in the list is a duplicate (the lowest index is kept), and
//!    decodes beyond the list's capacity are counted as truncated.
//!
//! [`DecodeList::finish`] then unpacks the decodes, in list order, through
//! a callback, using the caller's [`CallHashes`]; [`DecodeList::finish_payloads`]
//! returns the decodes without unpacking. Neither the decoder nor the list
//! writes a hash table before `finish`.
//!
//! For the same input samples, configuration and starting call-table
//! state, the output is identical for any feed block sizes and any thread
//! count (see the crate's determinism promise).
//!
//! ```
//! use cat_ft8::decode::{
//!     Band, Candidate, CandidateScratch, Decode, DecodeConfig, DecodeList, Decoder, FrontEnd,
//!     CANDIDATES, HOST_DECODES,
//! };
//! use cat_ft8::message::NoHashes;
//! use cat_ft8::waveform::{synthesize, Placement};
//! use cat_ft8::{encode, SLOT_SAMPLES};
//!
//! // A slot with one signal (no noise, for brevity).
//! let enc = encode("CQ K1ABC FN42", &mut NoHashes).unwrap();
//! let mut slot = vec![0.0f32; SLOT_SAMPLES];
//! let mut at = Placement::slot(1_500.0, 0.2).unwrap();
//! at.amplitude = 0.1;
//! synthesize(&enc.symbols, &at, &mut slot).unwrap();
//!
//! // Caller-owned buffers (statics on a microcontroller).
//! let band = Band::DEFAULT;
//! let mut front = Box::new(FrontEnd::new());
//! let mut levels = vec![0u8; band.spectrogram_len()];
//! let mut candidates = vec![Candidate::default(); CANDIDATES];
//! // This band's sync scores fit in the front end, so no sync scratch.
//! assert_eq!(Decoder::sync_scratch_len(band), 0);
//! let mut decoder =
//!     Decoder::new(&mut front, &mut levels, &mut [], &mut candidates, band, DecodeConfig::HOST)
//!         .unwrap();
//! for block in slot.chunks(1_920) {
//!     decoder.feed(block);
//! }
//! let mut entries = vec![Decode::EMPTY; HOST_DECODES];
//! let mut list = DecodeList::new(&mut entries);
//! let report = decoder.decode(&mut Box::new(CandidateScratch::new()), &mut list);
//! assert_eq!(report.decoded, 1);
//! list.finish(&mut NoHashes, |d, text| {
//!     assert_eq!(text, Ok("CQ K1ABC FN42"));
//!     assert!((d.freq_hz - 1_500.0).abs() < 1.0 && (d.dt - 0.2).abs() < 0.02);
//! });
//! ```

use core::ops::ControlFlow;

/// An item that is `pub` with the `profile` feature (for the measurement
/// benches; UNSTABLE) and crate-private otherwise.
macro_rules! measurement_pub {
    ($(#[$m:meta])* $kw:ident $($rest:tt)*) => {
        #[cfg(feature = "profile")]
        $(#[$m])* pub $kw $($rest)*
        #[cfg(not(feature = "profile"))]
        $(#[$m])* pub(crate) $kw $($rest)*
    };
}

use super::apriori::{ApConfig, DecodeHints, Kind};
use super::bp::{decode_soft, BpDecode, BpFailure, BpScratch, CheckRule};
use super::fft::FftBuffer;
use super::frontend::BIN_HZ;
use super::frontend::{Band, FrontEnd, Spectrogram};
#[cfg(feature = "profile")]
use super::hypothesis::Measure;
use super::hypothesis::{self, Found, Hyp, SoftBits, Trace};
use super::multi_symbol;
use super::osd::{self, OsdScratch};
use super::snr;
use super::soft::soft_bits_by_metric;
use super::subtract::{subtract_unreported, SubtractConfig, MIN_SCRATCH_BYTES};
use super::sync::{self, Candidate, SyncReport, ROW_SECONDS};
use crate::ldpc::N;
use crate::message::{unpack, CallHashes, MessageType, NoHashes, Payload};
use crate::Error;

/// Recommended candidate buffer capacity (hosts and small targets): the
/// largest `DecodeConfig::candidates` the measurements cover. The presets
/// use fewer.
pub const CANDIDATES: usize = 200;
// The recommended buffer holds every preset's candidates.
const _: () = assert!(
    DecodeConfig::HOST.candidate_capacity() <= CANDIDATES
        && DecodeConfig::SMALL.candidate_capacity() <= CANDIDATES
);
/// Recommended decode-list capacity on a host. Below what `HOST`'s three
/// passes could list in the worst case ([`DecodeConfig::max_decodes`],
/// 200): validated up to 40 signals per slot; decodes beyond it are
/// counted as truncated and end the passes. Size the list from
/// [`DecodeConfig::max_decodes`] where it must never truncate.
pub const HOST_DECODES: usize = 128;
/// Recommended decode-list capacity on a small target.
pub const SMALL_DECODES: usize = 64;

/// Decoder settings. Start from [`DecodeConfig::HOST`] or
/// [`DecodeConfig::SMALL`] and change fields with the `with_*` setters
/// (the type is non-exhaustive, so later settings are not breaking
/// changes).
///
/// ```
/// use cat_ft8::decode::{CheckRule, DecodeConfig};
/// const MINE: DecodeConfig = DecodeConfig::HOST.with_rule(CheckRule::MinSum).with_candidates(100);
/// assert_eq!(MINE.candidates, 100);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DecodeConfig {
    /// The check-node rule of belief propagation.
    pub rule: CheckRule,
    /// Message-passing rounds before a candidate is given up.
    pub max_rounds: u8,
    /// Mean magnitude the soft bits are scaled to (the reliability scale
    /// belief propagation sees): above 0 and at most
    /// [`DecodeConfig::MAX_LLR_SCALE`].
    pub llr_scale: f32,
    /// Lowest sync score a candidate may have.
    pub min_score: i32,
    /// Candidates kept by the sync search (1–65 535); the candidate buffer
    /// needs at least this many entries.
    pub candidates: usize,
    /// Decoding passes, 1–3, run by [`Decoder::decode_passes`]: after each
    /// pass but the last, that pass's decodes are subtracted from the audio
    /// (a [tier-2](Decode::tier2) decode only once confirmed:
    /// [`DecodeList::to_subtract`]) and the residual is decoded again. 1 is
    /// the single-pass decoder.
    /// [`Decoder::decode`] always runs one pass. More than one needs the
    /// slot's audio as a writable buffer (720 000 bytes for a whole slot)
    /// and the subtraction's stack (see [`Decoder::decode_passes`]).
    pub passes: u8,
    /// Candidates kept by the sync search in every pass after the first
    /// (1–65 535); the candidate buffer needs at least this many entries
    /// too ([`DecodeConfig::candidate_capacity`]).
    pub later_candidates: usize,
    /// How each decode is subtracted between passes.
    pub subtract: SubtractConfig,
    /// A deterministic work cap: [`Decoder::decode_passes`] starts a
    /// further pass only if the subtractions it needs, added to those
    /// already made, are at most this many (`None`, the default: no cap).
    /// The passes that run are exactly those an uncapped decode runs
    /// first, so a capped slot's output is a prefix of the uncapped one's
    /// and as reproducible.
    pub max_subtractions: Option<u16>,
    /// When pass 1 leaves a single decode to subtract (and truncates none;
    /// a [tier-2](Decode::tier2) decode is not subtracted, so it does not
    /// count), pass 2 runs only if that decode's [`Decode::snr_db`] is at least this
    /// many dB (`None`: it always runs). A later pass finds signals that
    /// the decodes subtracted before it were hiding: a strong signal can
    /// hide weaker ones beside it, a weak one can hide little that is
    /// still decodable. A slot ended this way is reported as
    /// [`PassesEnd::WeakLoneDecode`]; its output is pass 1's, as
    /// reproducible as any. −17 dB in [`DecodeConfig::HOST`]; NaN is an
    /// invalid setting.
    ///
    /// Checked only before pass 2; a single pass-2 decode, however weak,
    /// does not end pass 3. A weak pass-2 decode is often a signal that
    /// a strong pass-1 decode was hiding, and pass 3 can still find
    /// another one beside that strong signal, so the same test before
    /// pass 3 loses messages. Exactly one decode, because a pass 1 of
    /// several decodes all below the minimum is too rare in the
    /// measurements to choose a minimum for.
    pub lone_decode_min_snr: Option<f32>,
    /// Ordered-statistics decoding of the candidates belief propagation
    /// fails on ([`OsdConfig`]): `OsdConfig::new(10, 21).with_tier2(31)` in
    /// [`DecodeConfig::HOST`], `None` (off) in [`DecodeConfig::SMALL`].
    /// `None`, or zero candidates, gives the decoder's output without it.
    pub osd: Option<OsdConfig>,
    /// A second attempt on those of each pass's first `retry` candidates
    /// (by sync score) that the first attempt fails on: belief propagation on soft bits
    /// from the tones' linear amplitude rather than the logarithm of their
    /// power, then, where [`DecodeConfig::osd`] runs on the candidate,
    /// OSD-1 on those soft bits with its two tiers ([`OsdConfig`]). 10 in
    /// [`DecodeConfig::HOST`] and [`DecodeConfig::SMALL`]; 0 turns it off,
    /// and the output is then as without it.
    ///
    /// The logarithm of the power compresses a strong neighbour's leakage
    /// and so suits crowded slots; the amplitude keeps a weak or spread
    /// signal's tones apart where the logarithm of a faded symbol's noise
    /// does not. A candidate the first attempt decodes is decoded as
    /// without the option. The second attempt uses the candidate's own
    /// storage ([`CandidateScratch`]), so it needs no memory of its own; a
    /// candidate it runs on is reported as [`Stage::SecondAttempt`], and
    /// its result is the second attempt's (a decode, or that attempt's
    /// failure). The counts take in both attempts' work:
    /// [`CandidateScratch::last_rounds`] and [`PassReport::bp_rounds`] add
    /// their rounds, [`DecodeReport::crc_failed`] their CRC failures.
    /// A third attempt may follow the second
    /// ([`DecodeConfig::multi_symbol`]), on the same candidates.
    pub retry: u16,
    /// A third attempt, by multi-symbol detection, on those of each pass's
    /// first [`DecodeConfig::retry`] candidates that the second attempt
    /// fails on (see [`MultiSymbolConfig`]). **Only where the candidate
    /// decode has the slot's audio** (the passes and
    /// [`Decoder::decode_candidate_with_audio`]); [`Decoder::decode`] and
    /// [`Decoder::decode_candidate`] never run it.
    /// `MultiSymbolConfig::new(3_000, 28)` in [`DecodeConfig::HOST`],
    /// `None` in [`DecodeConfig::SMALL`]; `None` turns it off, and the
    /// output is then as without it.
    pub multi_symbol: Option<MultiSymbolConfig>,
    /// Order 2 in the second attempt's OSD, where OSD runs on the
    /// candidate ([`DecodeConfig::osd`]; see [`Order2Config`]). **Only
    /// where the candidate decode has the slot's audio**, as for
    /// [`DecodeConfig::multi_symbol`]: the passes and
    /// [`Decoder::decode_candidate_with_audio`]; [`Decoder::decode`] and
    /// [`Decoder::decode_candidate`] run OSD-1 alone.
    /// `Order2Config::new(32, 28)` in [`DecodeConfig::HOST`], `None` in
    /// [`DecodeConfig::SMALL`] (which has no OSD); `None` turns it off,
    /// and the output is then as without it.
    pub order2: Option<Order2Config>,
    /// A-priori decoding's measurement-only modes (the `profile` feature;
    /// UNSTABLE). Here rather than in [`ApConfig`], whose fields are all
    /// public, so that the feature does not change that type's fields.
    #[cfg(feature = "profile")]
    #[doc(hidden)]
    pub ap_measure: Measure,
}

/// Ordered-statistics decoding of order 1 (OSD-1) after belief propagation
/// fails, for [`DecodeConfig::osd`]. On in [`DecodeConfig::HOST`] as
/// `OsdConfig::new(10, 21)`, the setting validated on fresh blocks (ADR 0024,
/// "Ordered-statistics decoding"), with a second tier up to 31 bits
/// (`with_tier2(31)`, below; amendment of 2026-11-10); off in
/// [`DecodeConfig::SMALL`]. Other
/// settings are not validated: its false-decode rate was counted at those
/// settings only.
///
/// On candidate `index < candidates` of a pass (the pass's best-scoring
/// candidates, as the sync search lists them) whose belief propagation
/// failed, OSD-1 on the candidate's soft bits gives the least-discrepancy
/// codeword among the hard decisions re-encoded on the most reliable basis
/// and its 91 one-bit flips. It is a decode when its message part is not
/// zero, its CRC holds, its payload unpacks with no call hashes
/// ([`NoHashes`]) and it is at most `max_distance` bits from the soft
/// bits' hard decisions (a soft bit of exactly 0 decided 0); the decode's
/// [`Decode::hard_errors`] is that distance and [`Decode::rounds`] belief
/// propagation's. It is then listed like any decode (and subtracted before
/// the next pass). The working storage is the candidate's
/// [`CandidateScratch`], so it needs no memory of its own.
///
/// **Two tiers.** On the soft bits of the second attempt
/// ([`DecodeConfig::retry`]) only, a codeword beyond `max_distance` and at
/// most [`OsdConfig::tier2_max_distance`] bits away is also a decode (tier
/// 2; the multi-symbol attempt's soft bits have a second tier of their
/// own, [`MultiSymbolConfig::tier2_max_distance`]) if, besides the tests above, it is a standard (type 1) message
/// whose two calls are neither hashed nor suffixed with `/R`, read from
/// the payload's fields. Beyond the first tier the CRC is nearly all that
/// stands between a candidate and a false decode, and those messages are
/// the few of its codewords that pass for a plausible exchange. A tier-2
/// decode is marked ([`Decode::tier2`]) and is not subtracted before the
/// next pass on its own evidence: only once a later candidate decodes the
/// same payload by belief propagation or within the first tier (see
/// [`DecodeList::push`]). The first attempt's OSD-1 accepts the first
/// tier only. `tier2_max_distance` at or below `max_distance` (as
/// [`OsdConfig::new`] sets it) leaves no second tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct OsdConfig {
    /// Each pass's first candidates (by sync score) it runs on.
    pub candidates: u16,
    /// The largest accepted Hamming distance from the hard decisions (the
    /// first tier).
    pub max_distance: u8,
    /// The largest Hamming distance of the second tier (above
    /// `max_distance`; otherwise no second tier).
    pub tier2_max_distance: u8,
}

impl OsdConfig {
    /// OSD-1 on each pass's first `candidates` candidates, accepting a
    /// codeword at most `max_distance` bits from the hard decisions; no
    /// second tier.
    pub const fn new(candidates: u16, max_distance: u8) -> Self {
        OsdConfig {
            candidates,
            max_distance,
            tier2_max_distance: max_distance,
        }
    }

    /// With a second tier up to `tier2_max_distance` bits (see the type's
    /// docs; at or below `max_distance`: none).
    pub const fn with_tier2(self, tier2_max_distance: u8) -> Self {
        OsdConfig {
            tier2_max_distance,
            ..self
        }
    }
}

/// The multi-symbol attempt, for [`DecodeConfig::multi_symbol`]: a third
/// attempt on a candidate both earlier attempts fail on, with soft bits
/// from the slot's audio over blocks of three symbols (S. Franke, B.
/// Somerville and J. Taylor, "The FT4 and FT8 Communication Protocols",
/// QEX, July/August 2020, §6) rather than from the spectrogram's levels.
///
/// The candidate's audio is mixed down to its centre (tone 3.5), filtered
/// by a 119-tap triangle and decimated by 60, and each symbol's tones are
/// taken by 32-point sums; the frequency error left after the candidate's
/// refinement is measured on the Costas arrays and taken out; and over
/// each block of three symbols (a data symbol and its neighbours) the
/// soft bits are taken by max-log over the powers of the block's coherent
/// sums. A weak or spread signal whose single symbols are lost in the
/// noise can still stand out over three. Then belief propagation, as
/// configured, and where [`DecodeConfig::osd`] runs on the candidate,
/// OSD-1 with its first tier at [`OsdConfig::max_distance`] and its second
/// (plain standard messages only, as on the second attempt) up to
/// [`MultiSymbolConfig::tier2_max_distance`]; a tier-2 decode is held back
/// from subtraction until confirmed, as the second attempt's is. `f32`
/// products and sums only (no FMA, no `f64`, no square root).
///
/// It runs on a candidate of rank below [`DecodeConfig::retry`] whose sync
/// score is at least [`MultiSymbolConfig::min_score`] and whose second
/// attempt failed, and only where the candidate decode has the slot's
/// audio: in the passes ([`Decoder::decode_passes`]) and through
/// [`Decoder::decode_candidate_with_audio`]. [`Decoder::decode`] and
/// [`Decoder::decode_candidate`] have no audio and never run it, so a
/// target that decodes from the spectrogram alone does not link it. Its
/// working storage is the candidate's [`CandidateScratch`] and, while its
/// soft bits are taken, the tone values (5 056 bytes) on the stack. Its
/// soft bits and belief propagation are reported as
/// [`Stage::MultiSymbol`], then [`Stage::Osd`] where OSD-1 runs.
///
/// The audio is read as the front end reads it: samples that are not
/// finite or lie beyond ±2¹⁶ are read as 0 and as the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct MultiSymbolConfig {
    /// The lowest sync score of a candidate it runs on.
    pub min_score: i32,
    /// The largest Hamming distance of OSD-1's second tier on its soft
    /// bits (at or below [`OsdConfig::max_distance`]: no second tier).
    pub tier2_max_distance: u8,
}

impl MultiSymbolConfig {
    /// On candidates whose sync score is at least `min_score`, OSD-1's
    /// second tier up to `tier2_max_distance` bits.
    pub const fn new(min_score: i32, tier2_max_distance: u8) -> Self {
        MultiSymbolConfig {
            min_score,
            tier2_max_distance,
        }
    }
}

/// Order 2 in the second attempt's OSD, for [`DecodeConfig::order2`]:
/// after OSD-1's search on the second attempt's soft bits, every pair of
/// the [`Order2Config::rows`] least reliable basis rows is flipped too (32
/// rows: 496 pairs), reusing OSD-1's elimination. The pairs' least-D
/// codeword, where it beats OSD-1's, is tested first, with the first tier
/// at [`OsdConfig::max_distance`] and its own second tier (plain standard
/// messages only) up to [`Order2Config::tier2_max_distance`]; if it is no
/// decode, OSD-1's codeword is tested with [`OsdConfig`]'s tiers, as
/// without order 2. The first attempt's OSD and the multi-symbol
/// attempt's are order 1 only. Reported as [`Stage::Osd2`] in place of
/// [`Stage::Osd`].
///
/// It reads no audio, but runs only where the candidate decode has it
/// (the passes), with the multi-symbol attempt: the host configurations,
/// for which it was measured. [`Decoder::decode`], the decode from the
/// spectrogram alone that small targets use, is as without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Order2Config {
    /// The least reliable basis rows whose pairs are flipped (below 2:
    /// none; above 91: 91).
    pub rows: u8,
    /// The largest Hamming distance of an order-2 codeword's second tier.
    pub tier2_max_distance: u8,
}

impl Order2Config {
    /// Pairs of the `rows` least reliable basis rows, the second tier up
    /// to `tier2_max_distance` bits.
    pub const fn new(rows: u8, tier2_max_distance: u8) -> Self {
        Order2Config {
            rows,
            tier2_max_distance,
        }
    }
}

impl DecodeConfig {
    /// Hosts: sum-product, 30 rounds, LLR scale 4, 100 candidates; three
    /// passes ([`Decoder::decode_passes`]) with 50 candidates in each
    /// further pass and two-symbol (3 840-sample) subtraction segments.
    ///
    /// 100 candidates decode the same messages as 200 on the measured
    /// sets for much less belief-propagation work; in further passes 50
    /// decode all but 4 of the 42 437 messages 200 do (the `crowded`,
    /// `wide` and `fading` sets, three passes; a figure to re-measure
    /// whenever the further-pass count changes). Validated up to 40
    /// signals per slot; for busier bands raise them with
    /// [`DecodeConfig::with_candidates`] and
    /// [`DecodeConfig::with_later_candidates`]. [`Decoder::decode`] runs
    /// the first pass only.
    ///
    /// OSD-1 ([`OsdConfig::new(10, 21)`](OsdConfig::new)) runs on each
    /// pass's 10 best-scoring candidates that belief propagation fails
    /// on; `with_osd(None)` (or zero candidates) turns it off.
    ///
    /// The second attempt ([`DecodeConfig::retry`] 10) runs on those of
    /// each pass's 10 best-scoring candidates that the first attempt fails
    /// on, and its
    /// OSD-1 has a second tier up to 31 bits
    /// ([`with_tier2(31)`](OsdConfig::with_tier2)); `with_retry(0)` turns
    /// the second attempt off, and with OSD-1 at
    /// [`OsdConfig::new(10, 21)`](OsdConfig::new) the decoder is as before
    /// it. The limit of 31 is the largest at which the second tier's
    /// counted false decodes on 6.9 million test empty slots keep
    /// the 95% upper bound of its rate at or below 5 × 10⁻⁶ per slot. On
    /// 6.9 million fresh empty slots this preset made 15 false decodes,
    /// all of the second tier: 95% upper bound 4.6 × 10⁻⁶ per slot,
    /// against a budget of 1 × 10⁻⁵ (ADR 0024, amendment of 2026-11-10).
    ///
    /// Where the candidate decode has the slot's audio (the passes, so
    /// not [`Decoder::decode`]), the second attempt's OSD also tries
    /// order 2 over pairs of the 32 least reliable basis rows, its second
    /// tier up to 28 bits ([`Order2Config::new(32, 28)`](Order2Config::new)),
    /// and a third attempt by multi-symbol detection runs on those of the
    /// 10 that the second attempt fails on whose sync score is at least
    /// 3 000, its OSD-1's second tier up to 28 bits
    /// ([`MultiSymbolConfig::new(3_000, 28)`](MultiSymbolConfig::new)).
    /// `with_order2(None)` and `with_multi_symbol(None)` turn them off,
    /// and with both off the passes are as before them. The limit of 28
    /// bits and the minimum score were chosen on test data (weak and
    /// spread signals); on 6.9 million test empty slots the counted false
    /// decodes of every later attempt's OSD keep the 95% upper bound of
    /// the rate at 6.75 × 10⁻⁶ per slot, against the budget of 1 × 10⁻⁵.
    /// Provisional until measured on independent data.
    ///
    /// Pass 2 is skipped when pass 1 leaves a single decode to subtract,
    /// below −17 dB ([`DecodeConfig::lone_decode_min_snr`]):
    /// `with_lone_decode_min_snr(None)` always runs it.
    pub const HOST: DecodeConfig = DecodeConfig {
        rule: CheckRule::SumProduct,
        max_rounds: 30,
        llr_scale: 4.0,
        min_score: 0,
        candidates: 100,
        passes: 3,
        later_candidates: 50,
        subtract: SubtractConfig::DEFAULT.with_segment(2 * crate::SAMPLES_PER_SYMBOL),
        max_subtractions: None,
        lone_decode_min_snr: Some(-17.0),
        osd: Some(OsdConfig::new(10, 21).with_tier2(31)),
        retry: 10,
        multi_symbol: Some(MultiSymbolConfig::new(3_000, 28)),
        order2: Some(Order2Config::new(32, 28)),
        #[cfg(feature = "profile")]
        ap_measure: Measure::HOST,
    };

    /// Small targets: normalised min-sum, which costs about a third as
    /// much per round as sum-product, 75 candidates, one pass (a small
    /// target cannot hold the slot's residual) and no OSD-1 (not validated
    /// for it); otherwise as [`DecodeConfig::HOST`], the second attempt
    /// included (belief propagation only), but without order 2 or the
    /// multi-symbol attempt (a small target decodes from the spectrogram;
    /// it has no slot audio to give the candidates).
    ///
    /// Fewer candidates trim the cost further for a small target's budget.
    /// Validated up to 40 signals per slot; for busier bands raise it with
    /// [`DecodeConfig::with_candidates`]. Provisional until measured on
    /// such a target.
    pub const SMALL: DecodeConfig = DecodeConfig {
        rule: CheckRule::MinSum,
        candidates: 75,
        passes: 1,
        osd: None,
        multi_symbol: None,
        order2: None,
        ..DecodeConfig::HOST
    };

    /// With a-priori decoding's measurement-only modes (UNSTABLE).
    #[cfg(feature = "profile")]
    #[doc(hidden)]
    pub const fn with_ap_measure(self, ap_measure: Measure) -> Self {
        DecodeConfig { ap_measure, ..self }
    }

    /// The soft bits a-priori hypotheses run on.
    #[inline(always)]
    pub(crate) fn ap_soft(&self) -> SoftBits {
        #[cfg(feature = "profile")]
        return self.ap_measure.soft;
        #[cfg(not(feature = "profile"))]
        SoftBits::Amplitude
    }

    /// What an a-priori decode's `rounds` reports.
    #[inline(always)]
    pub(crate) fn ap_trace(&self) -> Trace {
        #[cfg(feature = "profile")]
        return self.ap_measure.trace;
        #[cfg(not(feature = "profile"))]
        Trace::Rounds
    }

    /// Whether an a-priori decode's distance is over all 174 bits.
    #[inline(always)]
    pub(crate) fn ap_total(&self) -> bool {
        #[cfg(feature = "profile")]
        return self.ap_measure.total;
        #[cfg(not(feature = "profile"))]
        true
    }

    /// Whether an a-priori decode is subtracted on its own evidence.
    #[inline(always)]
    pub(crate) fn ap_subtract(&self) -> bool {
        #[cfg(feature = "profile")]
        return self.ap_measure.subtract;
        #[cfg(not(feature = "profile"))]
        false
    }

    /// With check-node rule `rule`.
    pub const fn with_rule(self, rule: CheckRule) -> Self {
        DecodeConfig { rule, ..self }
    }

    /// With at most `max_rounds` message-passing rounds.
    pub const fn with_max_rounds(self, max_rounds: u8) -> Self {
        DecodeConfig { max_rounds, ..self }
    }

    /// With soft bits scaled to mean magnitude `llr_scale`.
    pub const fn with_llr_scale(self, llr_scale: f32) -> Self {
        DecodeConfig { llr_scale, ..self }
    }

    /// With minimum sync score `min_score`.
    pub const fn with_min_score(self, min_score: i32) -> Self {
        DecodeConfig { min_score, ..self }
    }

    /// With a candidate capacity of `candidates`.
    pub const fn with_candidates(self, candidates: usize) -> Self {
        DecodeConfig { candidates, ..self }
    }

    /// With `passes` decoding passes (1–3). More than one runs only through
    /// [`Decoder::decode_passes`] (or [`Decoder::decode_further_passes`]),
    /// which needs the audio buffer and
    /// [`SUBTRACT_STACK_BYTES`](super::SUBTRACT_STACK_BYTES) of stack plus
    /// call frames for each subtraction.
    pub const fn with_passes(self, passes: u8) -> Self {
        DecodeConfig { passes, ..self }
    }

    /// With `later_candidates` candidates in every pass after the first.
    pub const fn with_later_candidates(self, later_candidates: usize) -> Self {
        DecodeConfig {
            later_candidates,
            ..self
        }
    }

    /// With subtraction settings `subtract`.
    pub const fn with_subtract(self, subtract: SubtractConfig) -> Self {
        DecodeConfig { subtract, ..self }
    }

    /// With at most `max_subtractions` subtractions per slot (`None`: no
    /// cap); see [`DecodeConfig::max_subtractions`].
    pub const fn with_max_subtractions(self, max_subtractions: Option<u16>) -> Self {
        DecodeConfig {
            max_subtractions,
            ..self
        }
    }

    /// With pass 2 after a single pass-1 decode to subtract run only if
    /// that decode's SNR is at least `lone_decode_min_snr` dB (`None`: always); see
    /// [`DecodeConfig::lone_decode_min_snr`].
    pub const fn with_lone_decode_min_snr(self, lone_decode_min_snr: Option<f32>) -> Self {
        DecodeConfig {
            lone_decode_min_snr,
            ..self
        }
    }

    /// With ordered-statistics decoding `osd` (`None`: off); see
    /// [`OsdConfig`].
    pub const fn with_osd(self, osd: Option<OsdConfig>) -> Self {
        DecodeConfig { osd, ..self }
    }

    /// With a second attempt on those of each pass's first `retry`
    /// candidates that the first attempt fails on (0: off); see
    /// [`DecodeConfig::retry`].
    pub const fn with_retry(self, retry: u16) -> Self {
        DecodeConfig { retry, ..self }
    }

    /// With order 2 in the second attempt's OSD `order2` (`None`: off);
    /// see [`Order2Config`].
    pub const fn with_order2(self, order2: Option<Order2Config>) -> Self {
        DecodeConfig { order2, ..self }
    }

    /// With [`DecodeConfig::multi_symbol`] set to `multi_symbol`.
    pub const fn with_multi_symbol(self, multi_symbol: Option<MultiSymbolConfig>) -> Self {
        DecodeConfig {
            multi_symbol,
            ..self
        }
    }

    /// Entries the candidate buffer needs: the larger of
    /// [`DecodeConfig::candidates`] and [`DecodeConfig::later_candidates`]
    /// (whatever the pass count, so [`Decoder::find_later_candidates`] is
    /// never cut short).
    pub const fn candidate_capacity(&self) -> usize {
        if self.later_candidates > self.candidates {
            self.later_candidates
        } else {
            self.candidates
        }
    }

    /// The most decodes [`Decoder::decode_passes`] can list for one slot
    /// (each candidate gives at most one): [`DecodeConfig::candidates`]
    /// plus [`DecodeConfig::later_candidates`] for every further pass.
    /// A list this long never truncates. 200 for `HOST`, 75 for `SMALL`.
    pub const fn max_decodes(&self) -> usize {
        let later = self.passes.saturating_sub(1) as usize;
        self.candidates + later * self.later_candidates
    }

    /// The most decoding passes.
    pub const MAX_PASSES: u8 = 3;

    /// The largest soft-bit scale accepted. Far beyond any useful value
    /// (4 is the default); much larger scales overflow belief propagation's
    /// sums and give meaningless results.
    pub const MAX_LLR_SCALE: f32 = 1_000.0;

    fn check(&self) -> Result<(), Error> {
        // NaN fails both comparisons.
        let scale_ok = self.llr_scale > 0.0 && self.llr_scale <= Self::MAX_LLR_SCALE;
        let counts = 1..=usize::from(u16::MAX);
        let count_ok = counts.contains(&self.candidates) && counts.contains(&self.later_candidates);
        let passes_ok = (1..=Self::MAX_PASSES).contains(&self.passes);
        let lone_ok = !matches!(self.lone_decode_min_snr, Some(x) if x.is_nan());
        if scale_ok && count_ok && passes_ok && lone_ok && self.subtract.validate().is_ok() {
            Ok(())
        } else {
            Err(Error::InvalidConfig)
        }
    }
}

impl Default for DecodeConfig {
    fn default() -> Self {
        DecodeConfig::HOST
    }
}

/// One decoded message, without text.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Decode {
    /// The 77-bit payload.
    pub payload: Payload,
    /// Frequency of tone 0, Hz.
    pub freq_hz: f32,
    /// Start relative to the nominal 0.5 s, seconds.
    pub dt: f32,
    /// Signal-to-noise ratio in 2500 Hz, dB, against the noise near the
    /// signal (25–100 Hz either side; see the `snr` estimator's notes in
    /// the ADR). Where the receiver's passband is
    /// not flat this can differ from figures taken against a band-wide
    /// noise reference, most near the passband's edges.
    pub snr_db: f32,
    /// The candidate's sync score ([`Decode::score`]) above a byte of
    /// flags about the decode ([`Decode::tier2`], and one the list keeps
    /// between passes), one word: a sync score needs 18 of its bits (its
    /// magnitude is at most [`sync::MAX_SCORE`]), and a flag of its own
    /// would grow every list entry from 32 bytes to 36.
    pub(super) score_flags: i32,
    /// The candidate's index in the sync list.
    pub candidate: u16,
    /// Codeword bits that differ from the channel's hard decisions. The
    /// two decoders differ only at a soft bit of exactly 0, which has no
    /// hard decision: belief propagation never counts it, while an
    /// ordered-statistics decode ([`OsdConfig`]) decides it 0 and counts
    /// a codeword 1 there (its distance as accepted).
    pub hard_errors: u8,
    /// Message-passing rounds used (for an ordered-statistics decode,
    /// those of the belief propagation that failed before it).
    pub rounds: u8,
}

// No padding on any target: the payload's words are 4-byte aligned.
const _: () = assert!(core::mem::size_of::<Decode>() == 32);

/// The flags' bits below a [`Decode`]'s sync score.
const FLAG_BITS: u32 = 8;
// Any sync score shifted above the flags' byte fits in the word.
const _: () = assert!(sync::MAX_SCORE <= (i32::MAX >> FLAG_BITS));
/// An OSD-1 decode of the second tier ([`Decode::tier2`]).
const TIER2: i32 = 1;
/// A tier-2 entry of an earlier pass that a decode of the current pass
/// confirmed, to be subtracted before the next pass
/// ([`DecodeList::to_subtract`]): the list's own state, cleared by
/// [`DecodeList::next_pass`] and before [`Decoder::decode_passes`]
/// returns, and not compared by `Decode`'s `PartialEq`.
const CONFIRMED: i32 = 2;
/// An a-priori decode's kind number (1–5 of [`Kind`]; three bits, so
/// up to 7 with room for two more kinds), in bits 2–4 of the flags.
const AP_SHIFT: u32 = 2;
const AP_MASK: i32 = 7 << AP_SHIFT;

impl Decode {
    /// Placeholder contents for storage (for example a `static` array).
    pub const EMPTY: Decode = Decode {
        payload: Payload::ZERO,
        freq_hz: 0.0,
        dt: 0.0,
        snr_db: 0.0,
        score_flags: 0,
        candidate: 0,
        hard_errors: 0,
        rounds: 0,
    };

    /// The payload's message type.
    pub fn message_type(&self) -> MessageType {
        self.payload.message_type()
    }

    /// The candidate's sync score.
    pub fn score(&self) -> i32 {
        self.score_flags >> FLAG_BITS
    }

    /// Whether this is a tier-2 decode, one subtracted before the next pass
    /// only once a later decode confirms it ([`DecodeList::push`]): either
    /// an OSD-1 decode of the second tier (beyond
    /// [`OsdConfig::max_distance`], within
    /// [`OsdConfig::tier2_max_distance`], on the second attempt's soft bits,
    /// [`DecodeConfig::retry`]), or an a-priori decode ([`Decode::apriori`]
    /// is `Some`; see [`super::apriori`]). [`Decode::osd_tier2`] tells the
    /// first alone.
    pub fn tier2(&self) -> bool {
        self.score_flags & TIER2 != 0
    }

    /// Whether this is an OSD-1 decode of the second tier: [`Decode::tier2`]
    /// and not an a-priori decode.
    pub fn osd_tier2(&self) -> bool {
        self.tier2() && self.apriori().is_none()
    }

    /// The a-priori kind of this decode ([`super::apriori`]; `None` for a
    /// decode that relies on no hypothesis).
    pub fn apriori(&self) -> Option<Kind> {
        Kind::from_number(((self.score_flags & AP_MASK) >> AP_SHIFT) as u8)
    }

    /// The word of a sync score `score` and the flags `flags`.
    fn score_and(score: i32, flags: i32) -> i32 {
        debug_assert!(score.abs() <= sync::MAX_SCORE && (0..1 << FLAG_BITS).contains(&flags));
        (score << FLAG_BITS) | flags
    }

    /// Whether the list must still subtract this entry ([`CONFIRMED`]).
    fn confirmed(&self) -> bool {
        self.score_flags & CONFIRMED != 0
    }

    /// The word without the list's own state ([`CONFIRMED`]).
    fn compared_flags(&self) -> i32 {
        self.score_flags & !CONFIRMED
    }
}

/// Equal if every field reads the same ([`Decode::score`] and
/// [`Decode::tier2`] included; `f32` fields as `==` compares them). The
/// list's own mark of an entry still to be subtracted
/// ([`DecodeList::to_subtract`]) is not part of the decode, so two
/// decodes that differ only there are equal.
impl PartialEq for Decode {
    fn eq(&self, other: &Self) -> bool {
        self.payload == other.payload
            && self.freq_hz == other.freq_hz
            && self.dt == other.dt
            && self.snr_db == other.snr_db
            && self.compared_flags() == other.compared_flags()
            && self.candidate == other.candidate
            && self.hard_errors == other.hard_errors
            && self.rounds == other.rounds
    }
}

/// As the fields read: the sync score and the tier, not the word that
/// holds them.
impl core::fmt::Debug for Decode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Decode")
            .field("payload", &self.payload)
            .field("freq_hz", &self.freq_hz)
            .field("dt", &self.dt)
            .field("snr_db", &self.snr_db)
            .field("score", &self.score())
            .field("candidate", &self.candidate)
            .field("hard_errors", &self.hard_errors)
            .field("rounds", &self.rounds)
            .field("tier2", &self.tier2())
            .finish()
    }
}

impl Default for Decode {
    fn default() -> Self {
        Decode::EMPTY
    }
}

/// The stages of one candidate's decode, reported in this order by
/// [`Decoder::decode_candidate_staged`] (OSD's after each attempt it runs
/// on, as [`Stage::Osd2`] where order 2 runs). It exists for timing: a profiler
/// books the time since the previous report to the stage reported.
///
/// A profiling surface: stages will be added as the decoder grows (for
/// example further decoding methods), each a breaking change on purpose
/// so that every profiler's match on it is revisited. Match on it in
/// profiling and measurement code only, not to steer a decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Sub-grid refinement of the candidate's position.
    Refine,
    /// Soft bits at the refined position.
    SoftBits,
    /// Belief propagation, the CRC and the all-zero test.
    BeliefPropagation,
    /// Ordered-statistics decoding and its acceptance tests (only when
    /// [`DecodeConfig::osd`] runs it, after belief propagation failed).
    /// Reported again after [`Stage::SecondAttempt`] and
    /// [`Stage::MultiSymbol`] when it runs on their soft bits.
    Osd,
    /// The second attempt's soft bits and belief propagation (only when
    /// [`DecodeConfig::retry`] runs it, after the first attempt failed).
    SecondAttempt,
    /// Ordered-statistics decoding with order 2 on the second attempt's
    /// soft bits ([`DecodeConfig::order2`]), in place of [`Stage::Osd`]
    /// there.
    Osd2,
    /// The multi-symbol attempt's soft bits and belief propagation (only
    /// when [`DecodeConfig::multi_symbol`] runs it, after the second
    /// attempt failed).
    MultiSymbol,
    /// Re-encoding the decoded payload and estimating the SNR (decodes
    /// only).
    Snr,
    /// A-priori decoding (only through the hinted entry points, on a candidate every attempt failed): its soft
    /// bits and every hypothesis tried. It runs before [`Stage::Snr`]; it
    /// is listed after it so that the stages before it keep their
    /// [`Stage::index`].
    Apriori,
}

impl Stage {
    /// Every stage, in the order they first run, except that
    /// [`Stage::Apriori`] (added after the others) is last.
    pub const ALL: [Stage; 9] = [
        Stage::Refine,
        Stage::SoftBits,
        Stage::BeliefPropagation,
        Stage::Osd,
        Stage::SecondAttempt,
        Stage::Osd2,
        Stage::MultiSymbol,
        Stage::Snr,
        Stage::Apriori,
    ];

    /// The stage's position in [`Stage::ALL`].
    pub const fn index(self) -> usize {
        match self {
            Stage::Refine => 0,
            Stage::SoftBits => 1,
            Stage::BeliefPropagation => 2,
            Stage::Osd => 3,
            Stage::SecondAttempt => 4,
            Stage::Osd2 => 5,
            Stage::MultiSymbol => 6,
            Stage::Snr => 7,
            Stage::Apriori => 8,
        }
    }

    /// A short snake-case name (`refine`, `soft_bits`,
    /// `belief_propagation`, `osd`, `second_attempt`, `osd2`,
    /// `multi_symbol`, `snr`).
    pub const fn name(self) -> &'static str {
        match self {
            Stage::Refine => "refine",
            Stage::SoftBits => "soft_bits",
            Stage::BeliefPropagation => "belief_propagation",
            Stage::Osd => "osd",
            Stage::SecondAttempt => "second_attempt",
            Stage::Osd2 => "osd2",
            Stage::MultiSymbol => "multi_symbol",
            Stage::Snr => "snr",
            Stage::Apriori => "apriori",
        }
    }
}

/// The result of one candidate.
pub type CandidateResult = Result<Decode, BpFailure>;

/// Working storage for one candidate (soft bits, belief-propagation
/// messages or the ordered-statistics decoder's storage, and the noise
/// histogram, 5 488 bytes on 64-bit hosts). One per worker; every
/// candidate re-initialises it.
#[derive(Clone)]
pub struct CandidateScratch {
    llr: [f32; N],
    work: Work,
    /// The SNR estimate's histogram; once a candidate is over, its first
    /// entry holds the candidate's [`Earlier`] attempts for the counts. Shared
    /// in time: the estimate is the candidate's last use of it and the
    /// next one's clears it, so the counts need no memory of their own.
    hist: [u16; 256],
}

/// A candidate's attempts, in the order they run: the first (soft bits
/// from the logarithm of the tones' power), the second
/// ([`DecodeConfig::retry`]: their amplitude) and the multi-symbol one
/// ([`DecodeConfig::multi_symbol`]), with the audio it reads (from slot
/// sample 0, the first `skip` missing) and its setting.
#[derive(Clone, Copy)]
enum Attempt<'a> {
    First,
    Amplitude,
    MultiSymbol(&'a [f32], usize, MultiSymbolConfig),
}

/// What the counts need of a candidate's attempts before its last, once
/// the later ones have reused their storage; none when only the first
/// ran.
#[derive(Clone, Copy, Default)]
struct Earlier {
    /// Belief propagation's rounds, summed (at most 255).
    rounds: u8,
    /// The attempts whose belief propagation converged on a codeword whose
    /// CRC failed (and whose OSD-1, where it ran, found no decode).
    crc_failures: u8,
}

impl Earlier {
    /// As one histogram entry ([`CandidateScratch`]'s `hist[0]`): the
    /// rounds in the low byte, the CRC failures above; 0 for none.
    fn to_entry(self) -> u16 {
        u16::from(self.rounds) | u16::from(self.crc_failures) << 8
    }

    /// From [`Earlier::to_entry`].
    fn of_entry(e: u16) -> Earlier {
        Earlier {
            rounds: e as u8,
            crc_failures: (e >> 8) as u8,
        }
    }
}

measurement_pub! {
/// Belief propagation's storage, or OSD-1's: one memory for both. OSD-1
/// runs only after belief propagation has failed, when its storage is
/// idle, and the next candidate's belief propagation re-initialises it.
/// A safe enum (the crate forbids `unsafe`): its tag is the only memory
/// the sharing costs. The variants' sizes differ (belief propagation's,
/// 4 272 bytes, is the larger; OSD-1's is 3 576, so the one array of cells
/// grew this storage by 688 bytes rather than its own 984) by design:
/// boxing one would need a heap.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
#[doc(hidden)]
enum Work {
    Bp(BpScratch),
    Osd(OsdWork),
}
}

measurement_pub! {
/// OSD-1's storage, and belief propagation's round count for the
/// candidate (its own storage is gone). One field of `Work::Osd`, so that
/// the variant is filled in place: with two fields the compiler assembles
/// the whole value on the stack and copies it (3.6 KB more stack on a
/// Cortex-M33).
#[derive(Clone)]
#[doc(hidden)]
struct OsdWork {
    bp_rounds: u8,
    osd: OsdScratch,
}
}

impl Work {
    /// Fresh storage.
    pub const fn new() -> Self {
        Work::Bp(BpScratch::new())
    }

    /// Belief propagation's storage (fresh if OSD-1 had it).
    fn bp(&mut self) -> &mut BpScratch {
        if let Work::Osd(_) = self {
            *self = Work::Bp(BpScratch::new());
        }
        match self {
            Work::Bp(b) => b,
            Work::Osd(_) => unreachable!(),
        }
    }

    /// OSD-1's storage, taking over belief propagation's (whose round
    /// count it keeps).
    fn osd(&mut self) -> &mut OsdScratch {
        if let Work::Bp(b) = self {
            *self = Work::Osd(OsdWork {
                bp_rounds: b.rounds(),
                osd: OsdScratch::new(),
            });
        }
        match self {
            Work::Osd(o) => &mut o.osd,
            Work::Bp(_) => unreachable!(),
        }
    }

    /// Belief propagation's rounds for the last candidate.
    fn bp_rounds(&self) -> u8 {
        match self {
            Work::Bp(b) => b.rounds(),
            Work::Osd(o) => o.bp_rounds,
        }
    }
}

impl Default for Work {
    fn default() -> Self {
        Work::new()
    }
}

impl CandidateScratch {
    /// Zeroed storage (usable in a `static` initialiser).
    pub const fn new() -> Self {
        CandidateScratch {
            llr: [0.0; N],
            work: Work::Bp(BpScratch::new()),
            hist: [0; 256],
        }
    }
}

/// Working storage only: its contents are not printed.
impl core::fmt::Debug for CandidateScratch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CandidateScratch").finish_non_exhaustive()
    }
}

// Both presets' bands keep their sync scores in the front end.
const _: () = assert!(
    Decoder::sync_scratch_len(Band::DEFAULT) == 0 && Decoder::sync_scratch_len(Band::SMALL) == 0
);

// The smallest level buffer (one base bin) holds a subtraction's least
// working storage.
const _: () =
    assert!(super::frontend::ROWS * (1 + super::frontend::BINS_ABOVE_BAND) >= MIN_SCRATCH_BYTES);

/// The spectrogram's summary, the configuration and the last search; no
/// buffers are printed.
impl core::fmt::Debug for Decoder<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Decoder")
            .field("spectrogram", &self.spec)
            .field("config", &self.config)
            .field("sync", &self.sync)
            .finish_non_exhaustive()
    }
}

/// The decodes in the list (not the unused capacity) and the counts.
impl core::fmt::Debug for DecodeList<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DecodeList")
            .field("decodes", &self.finish_payloads())
            .field("capacity", &self.entries.len())
            .field("pushed", &self.next)
            .field("counts", &self.tally)
            .field("pass_start", &self.pass_start)
            .finish()
    }
}

impl CandidateScratch {
    /// Message-passing rounds the last candidate decoded with this scratch
    /// ran, whatever its result (for cost measurement): every attempt's
    /// where later ones ([`DecodeConfig::retry`],
    /// [`DecodeConfig::multi_symbol`]) ran, so up to three times
    /// [`DecodeConfig::max_rounds`], and with hints every a-priori
    /// hypothesis's ([`super::apriori`]). All but the last run's are held
    /// in one byte, so they count at most 255.
    pub fn last_rounds(&self) -> u16 {
        u16::from(self.earlier().rounds) + u16::from(self.work.bp_rounds())
    }

    /// How many of the last candidate's attempts before its last (with
    /// [`DecodeConfig::retry`], the first) had belief propagation converge
    /// on a codeword whose CRC failed: CRC failures its result does not
    /// show (that is the last attempt's). Where a-priori decoding turned
    /// the candidate into a decode, its last attempt's CRC failure is no
    /// longer the result and is counted here too; a-priori hypotheses are
    /// not attempts, and their CRC failures are not counted. The decoder's own passes count
    /// them in [`DecodeReport::crc_failed`]; a caller that runs candidates
    /// and pushes their results itself adds them with
    /// [`DecodeList::count_earlier_crc_failures`].
    pub fn earlier_crc_failures(&self) -> u8 {
        self.earlier().crc_failures
    }

    /// The last candidate's attempts before its last (`hist[0]` once it is
    /// over).
    fn earlier(&self) -> Earlier {
        Earlier::of_entry(self.hist[0])
    }
}

impl Default for CandidateScratch {
    fn default() -> Self {
        Self::new()
    }
}

/// What a decode did, never silently truncated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct DecodeReport {
    /// Sync local maxima at or above the minimum score.
    pub candidates_found: usize,
    /// Of those, kept (and tried).
    pub candidates_kept: usize,
    /// Of those, dropped because the candidate list was full.
    pub candidates_dropped: usize,
    /// Decodes: those in the list plus [`DecodeReport::decodes_truncated`].
    /// Exact (distinct payloads) unless truncation happened; then an upper
    /// bound, since a truncated payload is not kept and a repeat of it
    /// counts as truncated again.
    pub decoded: usize,
    /// Decodes not stored because the list was full (see
    /// [`DecodeReport::decoded`]).
    pub decodes_truncated: usize,
    /// Candidates that decoded a payload already in the list.
    pub duplicates: usize,
    /// Candidates that converged on the all-zero codeword (rejected).
    pub all_zero_rejected: usize,
    /// Belief-propagation attempts that converged on a codeword whose CRC
    /// failed: every attempt, so a candidate whose later attempts
    /// ([`DecodeConfig::retry`], [`DecodeConfig::multi_symbol`]) ran after
    /// such earlier ones counts once more for each than its result shows
    /// (the CRC trials, which is what bounds false decodes). An attempt
    /// whose OSD-1 then decodes is not counted; one that a-priori decoding
    /// then decodes is (a-priori hypotheses themselves are not attempts).
    /// Of these, [`DecodeReport::last_attempt_crc_failed`] are candidates'
    /// results.
    pub crc_failed: usize,
    /// Candidates whose result is a CRC failure (their last attempt's):
    /// with `decoded`, `duplicates`, `all_zero_rejected` and
    /// `not_converged`, one count per candidate kept. Without the later
    /// attempts, equal to [`DecodeReport::crc_failed`].
    pub last_attempt_crc_failed: usize,
    /// Candidates without a codeword within the round limit.
    pub not_converged: usize,
    /// Spectrogram rows filled (184 for a whole slot).
    pub rows_filled: usize,
    /// Non-finite input samples replaced by 0.0.
    pub sanitised_samples: usize,
    /// Input samples clamped to ±2¹⁶.
    pub clamped_samples: usize,
    /// Samples skipped (counted as zeros).
    pub skipped_samples: usize,
    /// Spectrogram levels at the bottom of the range.
    pub floored_levels: usize,
    /// Spectrogram levels at the top of the range.
    pub top_levels: usize,
}

/// The decoder: a spectrogram over the caller's buffers, the candidate list
/// (also the caller's), any sync scratch the band needs, and the
/// configuration.
///
/// A `Decoder` holds a slot's rows as they are fed, so it must live across
/// the whole slot: from [`Decoder::start_slot`] (or `new`) through the
/// last `feed` to the decode. One decoder serves every slot.
///
/// **Storage shared in time.** The sync search keeps its scores in the
/// [`FrontEnd`]'s FFT work area, which is free between rows, so a search
/// may run at any point of a slot and feeding may continue after it. The
/// front end's input window is not shared: it holds samples from one feed
/// to the next, across any search and candidates run between them. Nor is
/// the [`CandidateScratch`], of which threads running candidates need one
/// each.
pub struct Decoder<'a> {
    spec: Spectrogram<'a>,
    /// The sync scores when the band's do not fit in the FFT work area.
    scratch: &'a mut [f32],
    candidates: &'a mut [Candidate],
    config: DecodeConfig,
    sync: SyncReport,
}

impl<'a> Decoder<'a> {
    /// A decoder for `band` at the start of a slot. `levels` needs
    /// [`Band::spectrogram_len`] entries, `sync_scratch`
    /// [`Decoder::sync_scratch_len`] (none, `&mut []`, for any band up to
    /// 3 975 Hz wide given to [`Band::from_hz`]) and `candidates` at least
    /// [`DecodeConfig::candidate_capacity`] ([`Error::BufferTooSmall`]
    /// otherwise); [`Error::InvalidConfig`] for a bad configuration.
    pub fn new(
        front: &'a mut FrontEnd,
        levels: &'a mut [u8],
        sync_scratch: &'a mut [f32],
        candidates: &'a mut [Candidate],
        band: Band,
        config: DecodeConfig,
    ) -> Result<Self, Error> {
        config.check()?;
        if sync_scratch.len() < Self::sync_scratch_len(band)
            || candidates.len() < config.candidate_capacity()
        {
            return Err(Error::BufferTooSmall);
        }
        Ok(Decoder {
            spec: Spectrogram::new(front, levels, band)?,
            scratch: sync_scratch,
            candidates,
            config,
            sync: SyncReport::default(),
        })
    }

    /// Whether `band`'s sync scores fit in the FFT work area: bands of at
    /// most 1 280 base bins.
    const fn scores_fit_front_end(band: Band) -> bool {
        sync::scratch_len(band.base_bins()) <= FftBuffer::CELLS
    }

    /// Entries the `sync_scratch` buffer of [`Decoder::new`] needs for
    /// `band` (usable to size a `static`, or to check in a `const` that a
    /// band needs none): 0 for a band whose sync scores fit in the
    /// [`FrontEnd`], otherwise three rows of scores.
    pub const fn sync_scratch_len(band: Band) -> usize {
        if Self::scores_fit_front_end(band) {
            0
        } else {
            sync::scratch_len(band.base_bins())
        }
    }

    /// The configuration.
    pub fn config(&self) -> &DecodeConfig {
        &self.config
    }

    /// The spectrogram (read-only).
    pub fn spectrogram(&self) -> &Spectrogram<'a> {
        &self.spec
    }

    /// Starts a new slot (see [`Spectrogram::start_slot`]); the candidate
    /// list is emptied.
    pub fn start_slot(&mut self) {
        self.spec.start_slot();
        self.sync = SyncReport::default();
    }

    /// The level buffer as working storage (see
    /// [`Spectrogram::idle_levels`]), the decoder emptied as by
    /// [`Decoder::start_slot`]: no rows and no candidates until the next
    /// feed and search.
    fn idle_levels(&mut self) -> &mut [u8] {
        self.sync = SyncReport::default();
        self.spec.idle_levels()
    }

    /// Feeds 12 kHz samples (full scale ±1.0); see [`Spectrogram::feed`].
    ///
    /// Feeding after [`Decoder::find_candidates`] leaves the candidate list
    /// as it was (stale against the new rows) until [`Decoder::start_slot`]
    /// or another search.
    pub fn feed(&mut self, samples: &[f32]) -> usize {
        self.spec.feed(samples)
    }

    /// Feeds 16-bit samples; see [`Spectrogram::feed_i16`].
    pub fn feed_i16(&mut self, samples: &[i16]) -> usize {
        self.spec.feed_i16(samples)
    }

    /// Advances over missing samples; see [`Spectrogram::skip`].
    pub fn skip(&mut self, n: usize) -> usize {
        self.spec.skip(n)
    }

    /// Rows complete so far (0..=184).
    pub fn rows_filled(&self) -> usize {
        self.spec.rows_filled()
    }

    /// Step 1: searches the rows filled so far and lists the candidates
    /// (at most [`DecodeConfig::candidates`]).
    pub fn find_candidates(&mut self) -> SyncReport {
        self.search(self.config.candidates)
    }

    /// Step 1 of a pass after the first: as [`Decoder::find_candidates`],
    /// keeping at most [`DecodeConfig::later_candidates`].
    pub fn find_later_candidates(&mut self) -> SyncReport {
        self.search(self.config.later_candidates)
    }

    fn search(&mut self, limit: usize) -> SyncReport {
        // `new` checked the buffer holds `candidate_capacity()` entries,
        // at least either limit.
        let out = &mut self.candidates[..limit];
        let fits = Self::scores_fit_front_end(self.spec.band());
        let (rows, work) = self.spec.rows_and_work();
        let scratch = if fits { work } else { &mut *self.scratch };
        // The buffer sizes were checked in `new`, so this cannot fail.
        self.sync =
            sync::search_rows(rows, self.config.min_score, scratch, out).unwrap_or_default();
        self.sync
    }

    /// The candidates of the last search, in order.
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates[..self.sync.kept]
    }

    /// Step 2: decodes candidate `index` of the last search, re-initialising
    /// `scratch`. `None` if there is no such candidate.
    ///
    /// The candidate's position is refined to a fraction of a grid step
    /// from the sync scores of its neighbours; soft bits, frequency, time
    /// offset and SNR are taken at the refined position.
    pub fn decode_candidate(
        &self,
        index: usize,
        scratch: &mut CandidateScratch,
    ) -> Option<CandidateResult> {
        self.decode_candidate_staged(index, scratch, |_| {})
    }

    /// [`Decoder::decode_candidate`], calling `done` as each [`Stage`]
    /// ends, in order (the SNR stage only for a decode; OSD-1 once after
    /// each attempt it runs on), so a caller can time the stages. The
    /// result is the same.
    pub fn decode_candidate_staged(
        &self,
        index: usize,
        scratch: &mut CandidateScratch,
        done: impl FnMut(Stage),
    ) -> Option<CandidateResult> {
        self.decode_candidate_from(index, scratch, None, NoHints, done)
    }

    /// [`Decoder::decode_candidate_staged`] with the slot's audio, as the
    /// passes decode a candidate: `audio[0]` is slot sample 0 and the
    /// first `skip` samples are missing, as for [`Decoder::decode_passes`]
    /// (in a pass after the first, the residual it decodes). The audio is
    /// read by the multi-symbol attempt only
    /// ([`DecodeConfig::multi_symbol`]); without it the result is
    /// [`Decoder::decode_candidate_staged`]'s. A caller running the passes
    /// itself decodes each candidate this way to get the passes' results.
    pub fn decode_candidate_with_audio(
        &self,
        index: usize,
        scratch: &mut CandidateScratch,
        audio: &[f32],
        skip: usize,
        done: impl FnMut(Stage),
    ) -> Option<CandidateResult> {
        self.decode_candidate_audio_hints(index, scratch, audio, skip, NoHints, done)
    }

    /// [`Decoder::decode_candidate_with_audio`] with a-priori decoding
    /// ([`super::apriori`]): `hints` and its settings `ap`
    /// ([`ApConfig::HOST`] for the host presets; settings that fail
    /// [`ApConfig::check`] run no a-priori decoding). A caller running pass 1
    /// itself (as for [`Decoder::decode_further_passes_hinted`]) decodes
    /// each candidate this way to get [`Decoder::decode_passes_hinted`]'s
    /// results.
    #[allow(clippy::too_many_arguments)]
    pub fn decode_candidate_hinted(
        &self,
        index: usize,
        scratch: &mut CandidateScratch,
        audio: &[f32],
        skip: usize,
        hints: &DecodeHints<'_>,
        ap: &ApConfig,
        done: impl FnMut(Stage),
    ) -> Option<CandidateResult> {
        let h = Hinted::new(hints, ap);
        self.decode_candidate_audio_hints(index, scratch, audio, skip, h, done)
    }

    /// The candidate decode with the slot's audio and `hints` (the passes
    /// call it, as [`Decoder::decode_candidate_with_audio`] and
    /// [`Decoder::decode_candidate_hinted`] do).
    fn decode_candidate_audio_hints(
        &self,
        index: usize,
        scratch: &mut CandidateScratch,
        audio: &[f32],
        skip: usize,
        hints: impl HintSource,
        done: impl FnMut(Stage),
    ) -> Option<CandidateResult> {
        self.decode_candidate_from(index, scratch, Some((audio, skip)), hints, done)
    }

    /// The candidate decode, with the slot's audio and its `skip` where
    /// the caller has them. Inlined into both callers, so that without
    /// the audio the multi-symbol attempt is not compiled in.
    #[inline(always)]
    fn decode_candidate_from<H: HintSource>(
        &self,
        index: usize,
        scratch: &mut CandidateScratch,
        audio: Option<(&[f32], usize)>,
        hints: H,
        mut done: impl FnMut(Stage),
    ) -> Option<CandidateResult> {
        let c = *self.candidates().get(index)?;
        let CandidateScratch { llr, work, hist } = scratch;
        let (frac_row, frac_bin) = sync::refine(&self.spec, &c);
        done(Stage::Refine);
        // OSD-1 runs on this candidate after any attempt that fails.
        let osd = self
            .config
            .osd
            .filter(|cfg| index < usize::from(cfg.candidates));
        // Order 2 on the second attempt, where it may run.
        let order2 = audio.and(self.config.order2);
        // The multi-symbol attempt, where it may run on this candidate.
        let multi_symbol = match (audio, self.config.multi_symbol) {
            (Some((audio, skip)), Some(cfg)) if c.score >= cfg.min_score => {
                Some(Attempt::MultiSymbol(audio, skip, cfg))
            }
            _ => None,
        };
        let base = (self.spec.band().first_bin() + usize::from(c.base)) as f32 + frac_bin;
        // The first attempt, then on its failure (within `retry`) the
        // later ones: the same steps with other soft bits and OSD-1's
        // second tier, in the same soft-bit buffer and belief
        // propagation's storage, so they need no memory of their own. One
        // loop rather than the steps written out for each attempt: the
        // Cortex-M33 image's code is the smaller for it.
        let target = self.config.llr_scale;
        let mut attempt = Attempt::First;
        // The attempts before the last for the counts, as their histogram
        // entry (0: only the first ran), kept here because each attempt's
        // storage replaces the one before, and stored once the candidate
        // is over.
        let mut earlier = Earlier::default();
        let decoded = loop {
            // The soft bits, and OSD-1's second tier on them (at the first
            // tier's limit: none).
            let tier2 = match attempt {
                Attempt::First | Attempt::Amplitude => {
                    let amplitude = matches!(attempt, Attempt::Amplitude);
                    soft_bits_by_metric(&self.spec, &c, frac_row, frac_bin, target, llr, amplitude);
                    if !amplitude {
                        done(Stage::SoftBits);
                    }
                    osd.map_or(0, |cfg| {
                        if amplitude {
                            cfg.tier2_max_distance
                        } else {
                            cfg.max_distance
                        }
                    })
                }
                Attempt::MultiSymbol(audio, skip, cfg) => {
                    let t0 = multi_symbol::start_sample(c.start_row, frac_row);
                    multi_symbol::candidate_soft_bits(audio, skip, t0, base * BIN_HZ, target, llr);
                    cfg.tier2_max_distance
                }
            };
            let bp = work.bp();
            let mut decoded = decode_soft(llr, self.config.rule, self.config.max_rounds, bp);
            let rounds = bp.rounds();
            done(match attempt {
                Attempt::First => Stage::BeliefPropagation,
                Attempt::Amplitude => Stage::SecondAttempt,
                Attempt::MultiSymbol(..) => Stage::MultiSymbol,
            });
            if let (Err(failure), Some(cfg)) = (decoded, osd) {
                let t1 = cfg.max_distance;
                let (osd_decoded, stage) = match (attempt, order2) {
                    (Attempt::Amplitude, Some(o2)) => (
                        osd2_decode(llr, work.osd(), rounds, t1, tier2, o2),
                        Stage::Osd2,
                    ),
                    _ => (osd_decode(llr, work.osd(), rounds, t1, tier2), Stage::Osd),
                };
                decoded = osd_decoded.ok_or(failure);
                done(stage);
            }
            let next = match attempt {
                Attempt::First => Some(Attempt::Amplitude),
                Attempt::Amplitude => multi_symbol,
                Attempt::MultiSymbol(..) => None,
            };
            let next = next.filter(|_| decoded.is_err() && index < usize::from(self.config.retry));
            let Some(next) = next else {
                break decoded;
            };
            earlier = Earlier {
                rounds: earlier.rounds.saturating_add(rounds),
                crc_failures: earlier.crc_failures
                    + u8::from(matches!(decoded, Err(BpFailure::Crc))),
            };
            attempt = next;
        };
        // A-priori decoding on a failed candidate, where hints are given:
        // with `NoHints`, `get` is `None`, so the plain entry points compile
        // with none of it and `ap_kind` stays 0.
        let mut ap_kind = 0u8;
        let decoded = match (decoded, hints.get()) {
            (Err(failure), Some((h, ap))) if index < ap.rank_limit(h) => {
                // Belief propagation's rounds of the last attempt, which the
                // hypotheses' storage replaces, and of the hypotheses.
                let last_rounds = work.bp_rounds();
                let mut rounds_run = 0u32;
                let mut found = None;
                for amplitude in [true, false] {
                    match (self.config.ap_soft(), amplitude) {
                        (SoftBits::First, true) | (SoftBits::Amplitude | SoftBits::Last, false) => {
                            continue
                        }
                        (SoftBits::Last, true) => {}
                        // The amplitude attempt was the last: its soft bits
                        // are in place.
                        (_, true) if matches!(attempt, Attempt::Amplitude) => {}
                        _ => {
                            soft_bits_by_metric(
                                &self.spec, &c, frac_row, frac_bin, target, llr, amplitude,
                            );
                        }
                    }
                    found = apriori_decode(
                        llr,
                        index,
                        c.score,
                        h,
                        ap,
                        &self.config,
                        work,
                        NOT_SEEN,
                        &mut rounds_run,
                    );
                    if found.is_some() {
                        break;
                    }
                }
                done(Stage::Apriori);
                // The counts: every round run is in `last_rounds` once the
                // candidate is over (the earlier entry, saturating at 255,
                // plus the storage's last), and the last attempt's CRC
                // failure, which an a-priori decode replaces as the result,
                // is an earlier one's.
                let run = u32::from(earlier.rounds) + u32::from(last_rounds) + rounds_run;
                earlier.rounds = run.saturating_sub(u32::from(work.bp_rounds())).min(255) as u8;
                match found {
                    Some(f) => {
                        if matches!(failure, BpFailure::Crc) {
                            earlier.crc_failures = earlier.crc_failures.saturating_add(1);
                        }
                        ap_kind = f.kind.number();
                        let rounds = match self.config.ap_trace() {
                            Trace::Agreement => (f.agree.max(0.0) * 100.0 + 0.5) as u8,
                            Trace::Purity => (hypothesis::tone_purity(llr) * 100.0 + 0.5) as u8,
                            Trace::Rounds | Trace::RivalMargin => f.rounds,
                        };
                        Ok(BpDecode {
                            payload: f.payload,
                            rounds,
                            hard_errors: f.tested(self.config.ap_total()).min(255) as u8,
                            tier2: !self.config.ap_subtract(),
                        })
                    }
                    None => Err(failure),
                }
            }
            (d, ..) => d,
        };
        let result = decoded.map(|d| {
            let tones = crate::encode_payload(&d.payload);
            let snr_db = snr::estimate(&self.spec, &c, frac_row, frac_bin, &tones, hist);
            done(Stage::Snr);
            Decode {
                payload: d.payload,
                freq_hz: base * BIN_HZ,
                dt: c.dt() + frac_row * ROW_SECONDS,
                snr_db,
                score_flags: Decode::score_and(
                    c.score,
                    (if d.tier2 { TIER2 } else { 0 }) | (i32::from(ap_kind) << AP_SHIFT),
                ),
                candidate: index as u16,
                hard_errors: d.hard_errors,
                rounds: d.rounds,
            }
        });
        hist[0] = earlier.to_entry();
        Some(result)
    }

    /// Steps 1–3 on one thread: [`Decoder::find_candidates`], then
    /// [`Decoder::decode_candidate`] for every candidate in order, each
    /// result pushed into `list` (emptied first). Returns the report.
    /// One pass, whatever [`DecodeConfig::passes`] says (further passes
    /// need the audio: [`Decoder::decode_passes`]).
    pub fn decode(
        &mut self,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
    ) -> DecodeReport {
        self.find_candidates();
        list.clear();
        for i in 0..self.sync.kept {
            if let Some(r) = self.decode_candidate(i, scratch) {
                // In order by construction, so this cannot fail.
                let _ = list.push(i, &r);
                list.tally.earlier_crc_failed += usize::from(scratch.earlier_crc_failures());
            }
        }
        self.report(list)
    }

    /// Every configured pass ([`DecodeConfig::passes`]) over one slot's
    /// audio, on one thread, into `list` (emptied first). Returns the
    /// slot's report ([`PassesReport`]): whole-slot totals over every pass
    /// run, the passes run and why they ended.
    ///
    /// `audio[0]` is slot sample 0; the first `skip` samples are missing
    /// input (neither read nor written); a buffer shorter than a slot is a
    /// slot cut short. A longer one is decoded to the slot's end (as
    /// [`Decoder::feed`] takes it), but [`subtract`](super::subtract::subtract) reads and writes the
    /// whole buffer wherever a decoded waveform overlaps it. A `skip` at or
    /// beyond the buffer's end feeds no samples. Pass 1 runs [`Decoder::start_slot`],
    /// [`Decoder::skip`]`(skip)`, [`Decoder::feed`]`(&audio[skip..])`,
    /// [`Decoder::find_candidates`] and every candidate in order with the
    /// audio ([`Decoder::decode_candidate_with_audio`]) — exactly
    /// [`Decoder::decode`] after feeding the audio, but for the
    /// multi-symbol attempt ([`DecodeConfig::multi_symbol`]), which needs
    /// the audio — and then
    /// [`Decoder::decode_further_passes`] runs the rest. So on return
    /// `audio` holds the slot less every decode of every pass but the last
    /// (with one pass it is unchanged), and a payload is listed once, at
    /// its first decode.
    ///
    /// With one pass and no multi-symbol attempt this is
    /// [`Decoder::decode`] after feeding the audio: the same list, and the
    /// same report in [`PassesReport::report`].
    ///
    /// **Memory.** `scratch` is the candidates' working storage, as for
    /// [`Decoder::decode`]. The subtractions between passes hold their
    /// reference (46 080 bytes) in the spectrogram's level buffer, which is
    /// idle until the next pass refills it, so they need no storage of
    /// their own. A level buffer smaller than that
    /// ([`Band::spectrogram_len`] below
    /// [`SUBTRACT_SCRATCH_BYTES`](super::SUBTRACT_SCRATCH_BYTES): a band of
    /// 235 base bins or fewer, `hi − lo` up to 731.25 Hz) gives the same
    /// result, a little slower (the reference is run a second time where
    /// it does not fit); a level buffer padded to that size restores the
    /// single run. Besides the decoder's own frames, a subtraction needs
    /// [`SUBTRACT_STACK_BYTES`](super::SUBTRACT_STACK_BYTES) of stack plus
    /// its call frames (about 7.4 KB in all in the Cortex-M33 link check:
    /// `subtract` and its time search's frames; the larger figure in
    /// ADR 0024 adds the check program's own frames above them),
    /// only when more than one pass runs. The multi-symbol attempt, where
    /// configured, holds its tone values (5 056 bytes) on the stack while
    /// it takes a candidate's soft bits.
    ///
    /// The spectrogram ([`Decoder::spectrogram`]) and the candidates
    /// ([`Decoder::candidates`]) are the last pass's on return, unless the
    /// decode stopped ([`PassesEnd::Stopped`]) after a subtraction: then
    /// the decoder is as after [`Decoder::start_slot`] (no rows filled and
    /// no candidates).
    pub fn decode_passes(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
    ) -> PassesReport {
        self.decode_passes_staged(audio, skip, scratch, list, |_| ControlFlow::Continue(()))
    }

    /// [`Decoder::decode_passes`], calling `event` as each step of each
    /// pass ends (for timing) and with each pass's own counts. The result
    /// is the same while `event` returns [`ControlFlow::Continue`].
    ///
    /// If `event` returns [`ControlFlow::Break`], the decode stops at the
    /// next point where it can stop cleanly: after the current candidate
    /// pass, or after the current subtraction (then `audio` holds a
    /// partial residual and the next pass does not run). The list then
    /// holds every pass run so far, whole, and the report says
    /// [`PassesEnd::Stopped`], unless an end checked before it applies:
    /// a stop asked for during a pass reports the end that applies after
    /// it ([`PassesEnd::NothingNew`], [`PassesEnd::ListFull`],
    /// [`PassesEnd::WeakLoneDecode`] after pass 1, [`PassesEnd::AllPasses`]
    /// after the last pass) if the next pass would not have run anyway.
    /// This is a safety net for a deadline; a count-based limit
    /// ([`DecodeConfig::max_subtractions`]) keeps the output reproducible.
    pub fn decode_passes_staged(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
        mut event: impl FnMut(PassEvent<'_>) -> ControlFlow<()>,
    ) -> PassesReport {
        list.clear();
        let mut stop = false;
        let first = self.pass(
            1, audio, skip, scratch, list, NoHints, &mut event, &mut stop,
        );
        stop |= event(PassEvent::Done(&first)).is_break();
        self.further_passes(audio, skip, scratch, list, stop, NoHints, event)
    }

    /// [`Decoder::decode_passes_staged`] with a-priori decoding
    /// ([`super::apriori`]) on every pass: `hints` and its settings `ap`
    /// ([`ApConfig::HOST`] for the host presets). With no kind enabled
    /// that its hints can run, or settings that fail [`ApConfig::check`],
    /// the result is
    /// [`Decoder::decode_passes_staged`]'s bit for bit; a caller with no
    /// hints calls that.
    #[allow(clippy::too_many_arguments)]
    pub fn decode_passes_hinted(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
        hints: &DecodeHints<'_>,
        ap: &ApConfig,
        mut event: impl FnMut(PassEvent<'_>) -> ControlFlow<()>,
    ) -> PassesReport {
        let h = Hinted::new(hints, ap);
        list.clear();
        let mut stop = false;
        let first = self.pass(1, audio, skip, scratch, list, h, &mut event, &mut stop);
        stop |= event(PassEvent::Done(&first)).is_break();
        self.further_passes(audio, skip, scratch, list, stop, h, event)
    }

    /// Passes 2 and on ([`DecodeConfig::passes`]) after a pass 1 run
    /// separately, into the same `list`; returns the slot's report as
    /// [`Decoder::decode_passes`] does (pass 1 included).
    ///
    /// The decoder and `list` must be as pass 1 left them: the slot fed
    /// (by any blocks, with [`Decoder::feed`], [`Decoder::feed_i16`] or
    /// [`Decoder::skip`]) and decoded into `list` with [`Decoder::decode`]
    /// or the split API (adding its earlier attempts' CRC failures with
    /// [`DecodeList::count_earlier_crc_failures`] for the same
    /// counts), with no search or feed since. With the multi-symbol
    /// attempt ([`DecodeConfig::multi_symbol`]), pass 1's candidates are
    /// decoded as the passes decode them only through the split API with
    /// [`Decoder::decode_candidate_with_audio`]; [`Decoder::decode`] runs
    /// them without it. `audio` is the
    /// slot as pass 1 saw it, from slot sample 0, with `skip` as in
    /// [`Decoder::decode_passes`]; it is overwritten with the residual.
    ///
    /// This lets pass 1 be fed as the audio arrives, as `i16` blocks for
    /// example: [`Decoder::feed_i16`] takes sample `x` as
    /// `f32::from(x) / 32 768.0` (exactly; the scale is a power of two), so
    /// with `audio` holding those values the list, report and residual are
    /// bit for bit those of [`Decoder::decode_passes`] on `audio` (pass 1's
    /// candidates decoded with the audio where the multi-symbol attempt
    /// is configured).
    ///
    /// **Memory** as for [`Decoder::decode_passes`]: `scratch` is the
    /// candidates' (pass 1 can use the same one), the subtractions use the
    /// spectrogram's level buffer, and each subtraction needs
    /// [`SUBTRACT_STACK_BYTES`](super::SUBTRACT_STACK_BYTES) of stack plus
    /// its call frames.
    pub fn decode_further_passes(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
    ) -> PassesReport {
        self.decode_further_passes_staged(audio, skip, scratch, list, |_| ControlFlow::Continue(()))
    }

    /// [`Decoder::decode_further_passes`] with `event` as in
    /// [`Decoder::decode_passes_staged`] (from pass 2's first step; pass
    /// 1's steps and counts are the caller's).
    pub fn decode_further_passes_staged(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
        event: impl FnMut(PassEvent<'_>) -> ControlFlow<()>,
    ) -> PassesReport {
        self.further_passes(audio, skip, scratch, list, false, NoHints, event)
    }

    /// [`Decoder::decode_further_passes_staged`] with a-priori decoding on
    /// passes 2 and on: `hints` and `ap` as for
    /// [`Decoder::decode_passes_hinted`]. After a pass 1 whose candidates
    /// were decoded with [`Decoder::decode_candidate_hinted`] and the same
    /// hints, the list, report and residual are
    /// [`Decoder::decode_passes_hinted`]'s bit for bit.
    #[allow(clippy::too_many_arguments)]
    pub fn decode_further_passes_hinted(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
        hints: &DecodeHints<'_>,
        ap: &ApConfig,
        event: impl FnMut(PassEvent<'_>) -> ControlFlow<()>,
    ) -> PassesReport {
        let h = Hinted::new(hints, ap);
        self.further_passes(audio, skip, scratch, list, false, h, event)
    }

    /// Whether `d` is below [`DecodeConfig::lone_decode_min_snr`] (a NaN
    /// SNR is below any minimum).
    fn weak(&self, d: &Decode) -> bool {
        self.config
            .lone_decode_min_snr
            .is_some_and(|min| d.snr_db < min || d.snr_db.is_nan())
    }

    /// Passes 2.. after pass 1 (the decoder's state and `list`); `stop`
    /// if a stop was asked for during pass 1.
    #[allow(clippy::too_many_arguments)]
    fn further_passes(
        &mut self,
        audio: &mut [f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
        mut stop: bool,
        hints: impl HintSource,
        mut event: impl FnMut(PassEvent<'_>) -> ControlFlow<()>,
    ) -> PassesReport {
        // Pass 1's report: its search and input counters stay in the
        // totals (later passes' searches are added; the list's counts
        // are taken over the whole slot at the end).
        let mut totals = self.report(list);
        let mut out = PassesReport {
            passes_run: 1,
            ..PassesReport::default()
        };
        // Whether the audio is known to be within the input's limit,
        // carried from one subtraction to the next (`subtract_unreported`):
        // only the subtractions change it, so after the first whole check
        // each call checks only the samples the one before it wrote.
        let mut within = false;
        for pass in 2..=self.config.passes {
            let len = list.len();
            // The subtractions this pass needs (`DecodeList::to_subtract`):
            // the last pass's entries but its tier-2 ones, and the earlier
            // passes' tier-2 entries a decode in it confirmed. A pass that
            // listed only tier-2 decodes and confirmed none leaves the
            // residual as it was: nothing new.
            let need = list.to_subtract().count();
            let capped = self
                .config
                .max_subtractions
                .is_some_and(|cap| out.subtracted + out.subtract_failed + need > usize::from(cap));
            // The configured ends come before the limits: an unlimited
            // decode ends there too.
            out.end = if need == 0 {
                PassesEnd::NothingNew
            } else if pass == 2
                && need == 1
                && list.tally.truncated == 0
                && list.to_subtract().all(|d| self.weak(d))
            {
                PassesEnd::WeakLoneDecode
            } else if len == list.capacity() {
                PassesEnd::ListFull
            } else if stop {
                PassesEnd::Stopped
            } else if capped {
                PassesEnd::SubtractionCap
            } else {
                PassesEnd::AllPasses
            };
            if out.end != PassesEnd::AllPasses {
                break;
            }
            // The subtractions hold their reference in the level buffer, so
            // the decoder is emptied first (a stop leaves it so).
            let config = self.config.subtract;
            let levels = self.idle_levels();
            let (mut subtracted, mut failed) = (0, 0);
            for d in list.to_subtract() {
                // A decode's frequency and time are always valid for the
                // waveform, and the settings were checked in `new`, so
                // this does not fail; if it did, the audio would be left
                // as it was and the failure counted.
                let r = subtract_unreported(audio, d, skip, &config, levels, &mut within);
                debug_assert!(r.is_ok(), "subtracting {d:?}: {r:?}");
                if r.is_ok() {
                    subtracted += 1;
                } else {
                    failed += 1;
                }
                stop |= event(PassEvent::Step {
                    pass,
                    step: PassStep::Subtract,
                })
                .is_break();
                if stop {
                    break;
                }
            }
            out.subtracted += subtracted;
            out.subtract_failed += failed;
            if stop {
                out.end = PassesEnd::Stopped;
                break;
            }
            list.next_pass();
            let mut done = self.pass(
                pass, audio, skip, scratch, list, hints, &mut event, &mut stop,
            );
            done.subtracted = subtracted;
            done.subtract_failed = failed;
            stop |= event(PassEvent::Done(&done)).is_break();
            let r = &done.report;
            totals.candidates_found += r.candidates_found;
            totals.candidates_kept += r.candidates_kept;
            totals.candidates_dropped += r.candidates_dropped;
            out.passes_run = pass;
        }
        // Confirmed after the last subtractions (or left by a stop): the
        // list's own state, not the caller's.
        list.clear_confirmed();
        out.report = DecodeReport {
            candidates_found: totals.candidates_found,
            candidates_kept: totals.candidates_kept,
            candidates_dropped: totals.candidates_dropped,
            rows_filled: totals.rows_filled,
            sanitised_samples: totals.sanitised_samples,
            clamped_samples: totals.clamped_samples,
            skipped_samples: totals.skipped_samples,
            floored_levels: totals.floored_levels,
            top_levels: totals.top_levels,
            ..self.report_counts(&list.tally())
        };
        out
    }

    /// One pass: feed `audio` (from slot sample 0, `skip` missing), the
    /// search (pass 1's count or the later one) and every candidate in
    /// order into `list`. Returns the pass's counts (no subtraction
    /// counts); sets `stop` if `event` asks.
    #[allow(clippy::too_many_arguments)]
    fn pass(
        &mut self,
        pass: u8,
        audio: &[f32],
        skip: usize,
        scratch: &mut CandidateScratch,
        list: &mut DecodeList<'_>,
        hints: impl HintSource,
        event: &mut impl FnMut(PassEvent<'_>) -> ControlFlow<()>,
        stop: &mut bool,
    ) -> PassReport {
        let before = list.tally();
        self.start_slot();
        self.skip(skip);
        self.feed(audio.get(skip..).unwrap_or(&[]));
        *stop |= event(PassEvent::Step {
            pass,
            step: PassStep::Feed,
        })
        .is_break();
        if pass == 1 {
            self.find_candidates();
        } else {
            self.find_later_candidates();
        }
        *stop |= event(PassEvent::Step {
            pass,
            step: PassStep::Sync,
        })
        .is_break();
        let mut bp_rounds = 0;
        for i in 0..self.sync.kept {
            let r = self.decode_candidate_audio_hints(i, scratch, audio, skip, hints, |stage| {
                *stop |= event(PassEvent::Step {
                    pass,
                    step: PassStep::Candidate(stage),
                })
                .is_break();
            });
            bp_rounds += usize::from(scratch.last_rounds());
            if let Some(r) = r {
                // In order by construction, so this cannot fail.
                let _ = list.push(i, &r);
                list.tally.earlier_crc_failed += usize::from(scratch.earlier_crc_failures());
            }
        }
        let counts = list.tally().since(&before);
        PassReport {
            pass,
            first: before.len,
            subtracted: 0,
            subtract_failed: 0,
            earlier_duplicates: counts.earlier,
            bp_rounds,
            report: self.report_counts(&counts),
        }
    }

    /// The report for the last search, the last input fed and `list`.
    pub fn report(&self, list: &DecodeList<'_>) -> DecodeReport {
        self.report_counts(&list.tally())
    }

    /// The report for the last search, the last input fed and `c`.
    fn report_counts(&self, c: &Tally) -> DecodeReport {
        DecodeReport {
            candidates_found: self.sync.found,
            candidates_kept: self.sync.kept,
            candidates_dropped: self.sync.dropped,
            decoded: c.len + c.truncated,
            decodes_truncated: c.truncated,
            duplicates: c.duplicates,
            all_zero_rejected: c.all_zero,
            crc_failed: c.crc_failed + c.earlier_crc_failed,
            last_attempt_crc_failed: c.crc_failed,
            not_converged: c.not_converged,
            rows_filled: self.spec.rows_filled(),
            sanitised_samples: self.spec.sanitised_samples(),
            clamped_samples: self.spec.clamped_samples(),
            skipped_samples: self.spec.skipped_samples(),
            floored_levels: self.spec.floored_levels(),
            top_levels: self.spec.top_levels(),
        }
    }
}

/// OSD-1 on soft bits `llr` whose belief propagation failed, and the
/// tests its codeword must pass ([`OsdConfig`]): the first tier up to
/// `max_distance` bits, the second (plain standard messages only) up to
/// `tier2_max_distance` (at or below `max_distance`: none, as on the first
/// attempt). Kept out of line: a rare path, whose frame then never adds to
/// the candidate decode's.
#[inline(never)]
fn osd_decode(
    llr: &[f32; N],
    scratch: &mut OsdScratch,
    bp_rounds: u8,
    max_distance: u8,
    tier2_max_distance: u8,
) -> Option<BpDecode> {
    let best = osd::order1(llr, scratch);
    osd_accept(
        best.a91,
        best.distance,
        bp_rounds,
        max_distance,
        tier2_max_distance,
    )
}

/// OSD-2 on the second attempt's soft bits `llr` ([`Order2Config`]): OSD-1
/// with order 2 over the least reliable basis rows, then
/// [`osd2_accept`]. Out of line, as [`osd_decode`].
#[inline(never)]
fn osd2_decode(
    llr: &[f32; N],
    scratch: &mut OsdScratch,
    bp_rounds: u8,
    max_distance: u8,
    tier2_max_distance: u8,
    order2: Order2Config,
) -> Option<BpDecode> {
    let (best, pair) = osd::order2(llr, scratch, usize::from(order2.rows));
    let pair = pair.map(|p| (p.a91, p.distance));
    let tiers = (max_distance, tier2_max_distance, order2.tier2_max_distance);
    osd2_accept((best.a91, best.distance), pair, bp_rounds, tiers)
}

/// Order 2's decision: the pair's codeword (`(a91, distance)`, where it
/// beat OSD-1's) under the first tier and order 2's second tier; if it is
/// no decode, OSD-1's codeword under the first tier and OSD-1's second.
/// `tiers` is (first tier, OSD-1's second, order 2's second).
fn osd2_accept(
    best: (u128, u32),
    pair: Option<(u128, u32)>,
    bp_rounds: u8,
    tiers: (u8, u8, u8),
) -> Option<BpDecode> {
    let (t1, t2, o2) = tiers;
    pair.and_then(|(a91, d)| osd_accept(a91, d, bp_rounds, t1, o2))
        .or_else(|| osd_accept(best.0, best.1, bp_rounds, t1, t2))
}

/// The tests an OSD codeword (message part `a91`, `distance` bits from
/// the hard decisions) must pass to be a decode: within the first tier
/// (`max_distance`) any message, within the second (`tier2_max_distance`)
/// a plain standard one; the message part not zero, its CRC holding, its
/// payload unpacking with no call hashes.
#[inline(always)]
fn osd_accept(
    a91: u128,
    distance: u32,
    bp_rounds: u8,
    max_distance: u8,
    tier2_max_distance: u8,
) -> Option<BpDecode> {
    let tier1 = distance <= u32::from(max_distance);
    let tier2 = !tier1 && distance <= u32::from(tier2_max_distance);
    if !(tier1 || tier2) || a91 == 0 || !crate::crc::check(a91) {
        return None;
    }
    let payload = Payload::from_bits(a91 >> 14)?;
    unpack(&payload, &mut NoHashes).ok()?;
    if tier2 && !payload.is_plain_standard() {
        return None;
    }
    Some(BpDecode {
        payload,
        rounds: bp_rounds,
        hard_errors: distance as u8,
        tier2,
    })
}

/// How much farther than a whole message the QSO search's own best
/// codeword (another payload) may be for the whole message to be a decode.
/// The QSO search runs for this guard whenever a whole message is within
/// reach, even where [`Kind::Qso`] is not enabled or does not run on the
/// candidate (its rank, score or agreement), so that a whole message is
/// never accepted unguarded.
const FULL_MARGIN: u32 = 4;

/// One hypothesis's best admissible codeword: belief propagation on the
/// soft bits with the fixed bits set to ±`level` (in `buf`), and OSD-1 if
/// that gives no plain standard message that keeps them. Adds belief
/// propagation's rounds to `rounds_run`.
#[allow(clippy::too_many_arguments)]
fn hypothesis_best(
    llr: &[f32; N],
    h: &Hyp,
    agree: f32,
    level: f32,
    config: &DecodeConfig,
    rounds: u8,
    work: &mut Work,
    buf: &mut [f32; N],
    rounds_run: &mut u32,
) -> Option<Found> {
    let known = h.disagreements(llr);
    h.apply(llr, level, buf);
    let decoded = decode_soft(buf, config.rule, rounds, work.bp());
    *rounds_run += u32::from(work.bp_rounds());
    if let Ok(d) = decoded {
        if h.keeps(d.payload.bits()) && hypothesis::plain_message(&d.payload) {
            return Some(Found {
                kind: h.kind,
                payload: d.payload,
                distance: u32::from(d.hard_errors),
                known,
                rounds: d.rounds,
                agree,
                bp: true,
            });
        }
    }
    let o = osd::order1(buf, work.osd());
    hypothesis::admissible(o.a91, h).map(|p| Found {
        kind: h.kind,
        payload: p,
        distance: o.distance,
        known,
        rounds: 0,
        agree,
        bp: false,
    })
}

/// [`apriori_decode`] with no `seen`.
const NOT_SEEN: Option<&mut fn(&Found)> = None;

measurement_pub! {
/// A-priori decoding of one failed candidate on soft bits `llr`, with
/// `hints` and `ap`: the kinds in the order tried (qso, full, pair, own, cq), each
/// its hypotheses' best admissible codeword; the first kind whose best is
/// within its limit (and, for a whole message, passes
/// [`ApConfig::full_rival`]'s check) is the decode. Nothing on a candidate
/// with an erased symbol or above the purity limit. With `seen`, every
/// enabled kind's best is reported to it whatever its limit and every
/// kind runs (the empty-slot count); the result is then the decoder's as
/// without it, except that the rival check is not run (the count is of
/// the codewords before it). Generic over `seen` so that, unused, it is
/// not compiled at all. Adds belief propagation's rounds, over every
/// hypothesis it runs on, to `rounds_run`. Public with the `profile`
/// feature only.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn apriori_decode<S: FnMut(&Found) + ?Sized>(
    llr: &[f32; N],
    rank: usize,
    score: i32,
    hints: &DecodeHints<'_>,
    ap: &ApConfig,
    config: &DecodeConfig,
    work: &mut Work,
    mut seen: Option<&mut S>,
    rounds_run: &mut u32,
) -> Option<Found> {
    if hypothesis::has_erased_symbol(llr) || hypothesis::tone_purity(llr) > ap.max_purity {
        return None;
    }
    let m = hypothesis::mean_magnitude(llr);
    let level = ap.scale * m;
    let calibrating = seen.is_some();
    let total = config.ap_total();
    let mut out: Option<Found> = None;
    // The QSO's two calls before its whole messages: a whole message is a
    // decode only if the QSO's own search (which also finds the reports a
    // whole message cannot hold) has nothing better (`FULL_MARGIN`).
    let mut qso_best: Option<Found> = None;
    let mut qso_searched = false;
    for kind in Kind::TRIED {
        let r = ap.rule(kind);
        if !hints.enabled(kind) || rank >= usize::from(r.max_rank) || score < r.min_score {
            continue;
        }
        // The kind's hypotheses: up to 8, with their agreement.
        let mut hyps = [(
            0.0f32,
            Hyp {
                kind,
                mask: 0,
                value: 0,
            },
        ); 8];
        let mut n = 0;
        let mut best: Option<Found> = None;
        let mut take = |f: Found, best: &mut Option<Found>| {
            if let Some(s) = seen.as_mut() {
                s(&f);
            }
            if best.map_or(true, |b| f.tested(total) < b.tested(total)) {
                *best = Some(f);
            }
        };
        match kind {
            Kind::Full => {
                if let (Some(own), Some(other)) = (hints.own_call(), hints.other_call()) {
                    for p in hypothesis::full_payloads(own, other) {
                        let d = hypothesis::full_distance(llr, p);
                        if let Some(payload) = Payload::from_bits(p) {
                            let f = Found {
                                kind,
                                payload,
                                distance: d,
                                known: 0,
                                rounds: 0,
                                agree: 1.0,
                                bp: false,
                            };
                            take(f, &mut best);
                        }
                    }
                }
            }
            Kind::Pair => {
                n = hypothesis::best_pairs(
                    llr,
                    hints.pairs,
                    usize::from(ap.top),
                    r.min_agree,
                    &mut hyps,
                );
            }
            Kind::Qso | Kind::Own | Kind::Cq => {
                let h = match kind {
                    Kind::Qso => hints
                        .own_call()
                        .zip(hints.other_call())
                        .map(|(a, b)| Hyp::fields(kind, a, Some(b))),
                    Kind::Own => hints.own_call().map(|a| Hyp::fields(kind, a, None)),
                    _ => Some(Hyp::fields(kind, super::apriori::CQ_C28, None)),
                };
                if let Some(h) = h {
                    let g = h.agreement(llr);
                    if g >= r.min_agree {
                        hyps[0] = (g, h);
                        n = 1;
                    }
                }
            }
        }
        let mut buf = [0.0f32; N];
        for &(agree, h) in &hyps[..n] {
            let found = hypothesis_best(llr, &h, agree, level, config, ap.rounds, work, &mut buf, rounds_run);
            if let Some(f) = found {
                take(f, &mut best);
            }
        }
        if kind == Kind::Qso {
            qso_best = best;
            qso_searched = n > 0;
        }
        // The guard on its own: a whole message within reach, and the QSO
        // search did not run on this candidate (its kind not enabled, or
        // its rank, score or agreement test failed). Its result is never a
        // decode itself.
        if kind == Kind::Full && best.is_some() && !qso_searched {
            if let (Some(own), Some(other)) = (hints.own_call(), hints.other_call()) {
                let h = Hyp::fields(Kind::Qso, own, Some(other));
                let agree = h.agreement(llr);
                qso_best = hypothesis_best(llr, &h, agree, level, config, ap.rounds, work, &mut buf, rounds_run);
            }
        }
        if let (Kind::Full, Some(f), Some(q)) = (kind, best, qso_best) {
            if q.payload != f.payload && q.tested(total) <= f.tested(total) + FULL_MARGIN {
                best = None;
            }
        }
        if let Some(f) = best {
            if out.is_none() && f.tested(total) <= u32::from(r.limit) {
                #[cfg(feature = "profile")]
                let mut f = f;
                // The rival check of a whole message: not in the empty-slot
                // count (`seen`), which counts every codeword before it.
                if kind == Kind::Full && !calibrating {
                    #[cfg(feature = "profile")]
                    if config.ap_trace() == Trace::RivalMargin {
                        let (own, rival) = hypothesis::full_rival(llr, f.payload.bits());
                        f.rounds = ((rival - own) / m * 4.0 + 128.5) as u8;
                    }
                    if let Some(delta) = ap.full_rival {
                        if hypothesis::rival_within(llr, f.payload.bits(), delta * m) {
                            continue;
                        }
                    }
                }
                out = Some(f);
                if !calibrating {
                    break;
                }
            }
        }
    }
    out
}
}

/// Where a candidate decode's a-priori hints come from: [`NoHints`] for
/// the entry points that take none, or the caller's hints and settings
/// ([`Hinted`]). A type rather than a value, so that those entry points
/// compile with no a-priori code in them at all (their machine code is the
/// decoder's without a-priori decoding).
trait HintSource: Copy {
    fn get(&self) -> Option<(&DecodeHints<'_>, &ApConfig)>;
}

/// No hints ([`HintSource`]).
#[derive(Clone, Copy)]
struct NoHints;

impl HintSource for NoHints {
    #[inline(always)]
    fn get(&self) -> Option<(&DecodeHints<'_>, &ApConfig)> {
        None
    }
}

/// The caller's hints and settings ([`HintSource`]); none if the settings
/// fail [`ApConfig::check`].
#[derive(Clone, Copy)]
struct Hinted<'a, 'h> {
    hints: &'a DecodeHints<'h>,
    ap: &'a ApConfig,
    valid: bool,
}

impl<'a, 'h> Hinted<'a, 'h> {
    fn new(hints: &'a DecodeHints<'h>, ap: &'a ApConfig) -> Self {
        let valid = ap.check().is_ok();
        Hinted { hints, ap, valid }
    }
}

impl HintSource for Hinted<'_, '_> {
    #[inline(always)]
    fn get(&self) -> Option<(&DecodeHints<'_>, &ApConfig)> {
        self.valid.then_some((self.hints, self.ap))
    }
}

/// One step of a pass, reported by [`Decoder::decode_passes_staged`] as
/// it ends.
///
/// A profiling surface, like [`Stage`]: steps will be added as the decoder
/// grows, each a breaking change on purpose so that every profiler's
/// match on it is revisited. Match on it in profiling and measurement code
/// only, not to steer a decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassStep {
    /// One of the previous pass's decodes subtracted (passes after the
    /// first; reported once per decode, in list order).
    Subtract,
    /// `start_slot`, `skip` and `feed`.
    Feed,
    /// The sync search.
    Sync,
    /// One stage of one candidate's decode.
    Candidate(Stage),
}

/// What [`Decoder::decode_passes_staged`] reports as it goes.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PassEvent<'r> {
    /// A step of pass `pass` (from 1) ended.
    Step {
        /// The pass, from 1.
        pass: u8,
        /// The step.
        step: PassStep,
    },
    /// A pass ended: its own counts.
    Done(&'r PassReport),
}

/// One pass's counts (for profiling and measurement; the slot's totals
/// are [`Decoder::decode_passes`]'s [`PassesReport`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct PassReport {
    /// The pass, from 1.
    pub pass: u8,
    /// The list index of the pass's first new entry (the list's length
    /// when it began).
    pub first: usize,
    /// Decodes subtracted before the pass (0 in pass 1).
    pub subtracted: usize,
    /// Subtractions before the pass that failed (the audio left as it
    /// was). Not expected: every listed decode is a valid waveform.
    pub subtract_failed: usize,
    /// Of [`PassReport::report`]'s duplicates, those of a payload listed
    /// by an earlier pass: a subtraction that left a decodable signal, or
    /// a decode that confirms an earlier [tier-2](Decode::tier2) entry,
    /// which was never subtracted ([`DecodeList::push`]).
    pub earlier_duplicates: usize,
    /// Belief-propagation rounds run in the pass, over every candidate,
    /// every attempt that ran and, with hints, every a-priori hypothesis
    /// ([`CandidateScratch::last_rounds`]): a cost, not an outcome.
    pub bp_rounds: usize,
    /// The pass's own counts: its search, the input it fed (in a later
    /// pass the residual), and the list's counts during the pass
    /// ([`DecodeReport::decoded`]: new entries plus truncated).
    pub report: DecodeReport,
}

/// What [`Decoder::decode_passes`] did with a slot.
///
/// One meaning throughout: [`PassesReport::report`] is the whole slot.
/// Its search and list counts (candidates found, kept and dropped,
/// decoded, truncated, duplicates, all-zero, CRC failures, not converged)
/// are totals over every pass run, so they add up with the
/// [`PassReport`]s; its input counters (rows filled, sanitised, clamped,
/// skipped, floored and top levels) describe the slot's audio as pass 1
/// fed it (later passes feed the residual of the same samples; their
/// counters are in their [`PassReport`]s). With one pass it is
/// [`Decoder::decode`]'s report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct PassesReport {
    /// Whole-slot totals.
    pub report: DecodeReport,
    /// Passes run, from 1.
    pub passes_run: u8,
    /// Decodes subtracted, over every pass.
    pub subtracted: usize,
    /// Subtractions that failed, over every pass (not expected).
    pub subtract_failed: usize,
    /// Why no further pass ran.
    pub end: PassesEnd,
}

impl PassesReport {
    /// Whether a limit ended the passes before an unlimited decode would
    /// have: a full list, the subtraction cap or a stop asked for by the
    /// event callback. The output is then a prefix of the unlimited one.
    pub fn stopped_early(&self) -> bool {
        matches!(
            self.end,
            PassesEnd::ListFull | PassesEnd::SubtractionCap | PassesEnd::Stopped
        )
    }
}

/// Why [`Decoder::decode_passes`] ran no further pass: the first end that
/// applied. A diagnostic: a stop asked for during a pass shows as the end
/// that applies after it ([`PassesEnd::NothingNew`],
/// [`PassesEnd::ListFull`], [`PassesEnd::WeakLoneDecode`] after pass 1,
/// [`PassesEnd::AllPasses`] after the last pass) if one does, so a
/// deadline's overrun is not to be inferred from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PassesEnd {
    /// Every configured pass ran.
    #[default]
    AllPasses,
    /// The last pass run left nothing to subtract
    /// ([`DecodeList::to_subtract`]: no decode, or only
    /// [tier-2](Decode::tier2) ones and no confirmation), so another would
    /// find the same.
    NothingNew,
    /// Pass 1 left a single decode to subtract (and truncated none),
    /// weaker than [`DecodeConfig::lone_decode_min_snr`].
    WeakLoneDecode,
    /// The list was full after the last pass run: a further pass could
    /// only list what it truncated again.
    ListFull,
    /// The next pass's subtractions would exceed
    /// [`DecodeConfig::max_subtractions`].
    SubtractionCap,
    /// The event callback returned [`ControlFlow::Break`].
    Stopped,
}

impl PassesEnd {
    /// A short snake-case name (`all_passes`, `nothing_new`,
    /// `weak_lone_decode`, `list_full`, `subtraction_cap`, `stopped`).
    pub const fn name(self) -> &'static str {
        match self {
            PassesEnd::AllPasses => "all_passes",
            PassesEnd::NothingNew => "nothing_new",
            PassesEnd::WeakLoneDecode => "weak_lone_decode",
            PassesEnd::ListFull => "list_full",
            PassesEnd::SubtractionCap => "subtraction_cap",
            PassesEnd::Stopped => "stopped",
        }
    }
}

/// The decodes of a slot, in candidate-index order, over the caller's
/// storage (its length is the capacity).
pub struct DecodeList<'a> {
    entries: &'a mut [Decode],
    tally: Tally,
    /// The next candidate index expected.
    next: usize,
    /// The list's length when the current pass began.
    pass_start: usize,
}

/// A [`DecodeList`]'s counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Tally {
    /// Entries.
    len: usize,
    /// Decodes not stored because the list was full.
    truncated: usize,
    /// Decodes of a payload already listed.
    duplicates: usize,
    /// Of those, payloads listed before the current pass.
    earlier: usize,
    all_zero: usize,
    /// Results that are CRC failures.
    crc_failed: usize,
    /// Earlier attempts that failed so before a later one ran
    /// ([`CandidateScratch::earlier_crc_failures`]).
    earlier_crc_failed: usize,
    not_converged: usize,
}

impl Tally {
    /// The counts added since `before` (an earlier tally of the same list).
    fn since(&self, before: &Tally) -> Tally {
        Tally {
            len: self.len - before.len,
            truncated: self.truncated - before.truncated,
            duplicates: self.duplicates - before.duplicates,
            earlier: self.earlier - before.earlier,
            all_zero: self.all_zero - before.all_zero,
            crc_failed: self.crc_failed - before.crc_failed,
            earlier_crc_failed: self.earlier_crc_failed - before.earlier_crc_failed,
            not_converged: self.not_converged - before.not_converged,
        }
    }
}

impl<'a> DecodeList<'a> {
    /// An empty list over `entries`.
    pub fn new(entries: &'a mut [Decode]) -> Self {
        DecodeList {
            entries,
            tally: Tally::default(),
            next: 0,
            pass_start: 0,
        }
    }

    fn tally(&self) -> Tally {
        self.tally
    }

    /// Entries the list can hold.
    pub fn capacity(&self) -> usize {
        self.entries.len()
    }

    /// Starts another pass over the same slot: the next result pushed is
    /// candidate 0 again. The entries and counts stay, and a payload
    /// already listed (by any pass) is a duplicate. A caller running the
    /// passes itself first subtracts [`DecodeList::to_subtract`]; this
    /// ends that set (the marks of confirmed earlier entries are cleared).
    pub fn next_pass(&mut self) {
        self.clear_confirmed();
        self.next = 0;
        self.pass_start = self.tally.len;
    }

    /// The entries to subtract from the audio before the next pass, in
    /// the order [`Decoder::decode_passes`] subtracts them: the current
    /// pass's entries (since [`DecodeList::next_pass`]) that are not of
    /// [tier 2](Decode::tier2), then the earlier passes' tier-2 entries
    /// that a decode of the current pass confirmed ([`DecodeList::push`]).
    ///
    /// The rule for a caller that runs the passes itself: a tier-2 decode
    /// is never subtracted on its own evidence, only once a later decode
    /// confirms it, and then once. Subtract these, then call
    /// [`DecodeList::next_pass`]. An earlier entry's confirmation is held
    /// by the list until then; it is not part of the [`Decode`] (its
    /// `PartialEq` and `Debug` leave it out).
    pub fn to_subtract(&self) -> impl Iterator<Item = &Decode> + '_ {
        let (earlier, this) = self.finish_payloads().split_at(self.pass_start);
        this.iter()
            .filter(|e| !e.tier2())
            .chain(earlier.iter().filter(|e| e.confirmed()))
    }

    /// Clears every entry's confirmation mark ([`CONFIRMED`]).
    fn clear_confirmed(&mut self) {
        for e in &mut self.entries[..self.tally.len] {
            e.score_flags &= !CONFIRMED;
        }
    }

    /// Adds `n` CRC failures of candidates' earlier attempts to the counts
    /// ([`DecodeReport::crc_failed`]): the sum of each candidate's
    /// [`CandidateScratch::earlier_crc_failures`] after it ran.
    /// [`DecodeList::push`] sees only a candidate's result, which is its
    /// last attempt's; the decoder's own [`Decoder::decode`] and passes add
    /// these themselves, so only a caller that runs candidates and pushes
    /// their results itself needs this.
    pub fn count_earlier_crc_failures(&mut self, n: usize) {
        self.tally.earlier_crc_failed += n;
    }

    /// Decodes in the list.
    pub fn len(&self) -> usize {
        self.tally.len
    }

    /// Whether the list holds no decode.
    pub fn is_empty(&self) -> bool {
        self.tally.len == 0
    }

    /// Empties the list and its counts.
    pub fn clear(&mut self) {
        let entries = core::mem::take(&mut self.entries);
        *self = DecodeList::new(entries);
    }

    /// Step 3: the result of candidate `index`, which must be the next
    /// index (0 after `new` or `clear`), and a decode must carry that index;
    /// [`Error::OutOfOrder`] otherwise (nothing is changed).
    ///
    /// A decode of a payload already listed is a duplicate, except that it
    /// confirms a [tier-2](Decode::tier2) entry when it is not of tier 2
    /// itself (belief propagation, or OSD-1 within the first tier): it then
    /// takes the entry's place, so the entry carries the confirming
    /// decode's frequency, time, SNR, score, hard errors and rounds while
    /// keeping its position in the list and its candidate index (the
    /// tier-2 decode's, of the pass that listed it). The entry is then
    /// among [`DecodeList::to_subtract`] (as one of this pass's, or as a
    /// confirmed earlier one), which is how [`Decoder::decode_passes`]
    /// subtracts it before the next pass. Its duplicate is counted as
    /// before.
    pub fn push(&mut self, index: usize, result: &CandidateResult) -> Result<(), Error> {
        let carried = match result {
            Ok(d) => usize::from(d.candidate) == index,
            Err(_) => true,
        };
        if index != self.next || !carried {
            return Err(Error::OutOfOrder);
        }
        self.next += 1;
        let t = &mut self.tally;
        match result {
            Err(BpFailure::AllZero) => t.all_zero += 1,
            Err(BpFailure::Crc) => t.crc_failed += 1,
            Err(BpFailure::NotConverged) => t.not_converged += 1,
            Ok(d) => {
                // Truncated payloads are not kept: a repeat of one counts
                // as another truncated decode.
                if let Some(j) = self.entries[..t.len]
                    .iter()
                    .position(|e| e.payload == d.payload)
                {
                    t.duplicates += 1;
                    if j < self.pass_start {
                        t.earlier += 1;
                    }
                    let e = &mut self.entries[j];
                    if e.tier2() && !d.tier2() {
                        let candidate = e.candidate;
                        *e = *d;
                        e.candidate = candidate;
                        // Not subtracted when listed: an entry of an earlier
                        // pass is subtracted before the next one; one of this
                        // pass is among the pass's own entries.
                        if j < self.pass_start {
                            e.score_flags |= CONFIRMED;
                        }
                    }
                } else if t.len < self.entries.len() {
                    self.entries[t.len] = *d;
                    t.len += 1;
                } else {
                    t.truncated += 1;
                }
            }
        }
        Ok(())
    }

    /// Pushes `results[i]` as candidate `pushed() + i`, in order: `results`
    /// continues from the results already pushed ([`DecodeList::pushed`]).
    pub fn merge(&mut self, results: &[CandidateResult]) -> Result<(), Error> {
        for r in results {
            self.push(self.next, r)?;
        }
        Ok(())
    }

    /// Results pushed so far.
    pub fn pushed(&self) -> usize {
        self.next
    }

    /// The decodes, without unpacking.
    pub fn finish_payloads(&self) -> &[Decode] {
        &self.entries[..self.tally.len]
    }

    /// Unpacks every decode in order with `hashes`, calling `out` with the
    /// decode and its text, or the unpack error for a payload this crate
    /// cannot render (the decode is still reported).
    pub fn finish<H: CallHashes + ?Sized>(
        &self,
        hashes: &mut H,
        mut out: impl FnMut(&Decode, Result<&str, Error>),
    ) {
        for d in self.finish_payloads() {
            match unpack(&d.payload, hashes) {
                Ok(text) => out(d, Ok(text.as_str())),
                Err(e) => out(d, Err(e)),
            }
        }
    }
}

#[cfg(test)]
mod tests;

/// Measurement only (`profile`): not part of the crate's API.
#[cfg(feature = "profile")]
impl CandidateScratch {
    /// The last candidate's soft bits.
    pub fn soft_bits(&self) -> &[f32; N] {
        &self.llr
    }

    /// Belief propagation's totals after the last candidate's final round
    /// (`None` if OSD-1 has used their storage since).
    pub fn bp_totals(&self) -> Option<&[f32; N]> {
        match &self.work {
            Work::Bp(b) => Some(b.last_totals()),
            Work::Osd(_) => None,
        }
    }
}
