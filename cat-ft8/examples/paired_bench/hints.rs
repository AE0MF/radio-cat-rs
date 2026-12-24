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

//! A-priori hints for the bench's slots: a
//! simulated station that is party to one of the slot's QSOs, and a list
//! of recent call pairs of which each transmitted pair is in with a given
//! chance, filled up with pairs of random calls.

use cat_ft8::decode::apriori::{DecodeHints, CQ_C28};

use crate::common::Rng;
use crate::sets::{below, message, Sent};

/// How the bench makes a slot's hints (`hk`, `hp` settings).
#[derive(Clone, Copy, Debug, Default)]
pub struct HintSpec {
    /// Kinds enabled, bit `kind − 1` each (0: no hints).
    pub kinds: u8,
    /// Chance that a transmitted message's pair is in the recent list.
    pub pair_p: f64,
    /// The recent list's length (both orders of a pair count as two).
    pub pair_len: usize,
    /// The empty-slot count's first rank (`hr0`): lower ranks are not
    /// counted.
    pub rank_from: u16,
}

/// A slot's hints, owned.
pub struct HintStore {
    pub kinds: u8,
    pub own: Option<u32>,
    pub other: Option<u32>,
    pub pairs: Vec<[u32; 2]>,
}

impl HintStore {
    pub fn hints(&self) -> DecodeHints<'_> {
        DecodeHints {
            kinds: self.kinds,
            own: self.own,
            other: self.other,
            pairs: &self.pairs,
        }
    }
}

/// The two call fields of a standard payload.
pub fn fields(p: u128) -> (u32, u32) {
    (
        ((p >> 49) & 0x0fff_ffff) as u32,
        ((p >> 20) & 0x0fff_ffff) as u32,
    )
}

/// Random pairs of plain calls, as a busy band's would be.
fn random_pair(r: &mut Rng) -> [u32; 2] {
    let (_, p) = message(r, &[]);
    let (a, b) = fields(p.bits());
    if a == CQ_C28 {
        [CQ_C28, b]
    } else {
        [a, b]
    }
}

/// The hints' seed of slot `index` of `set` in `block`: the hint models
/// seed each slot's hints by its set, block and index.
pub fn slot_salt(set: &str, block: &str, index: usize) -> u64 {
    crate::sets::slot_seed(&format!("hints {set}"), block, index)
}

/// Whether `p` is a standard message (`i3` 1), the only kind whose call
/// fields the hints take.
fn standard(p: u128) -> bool {
    p & 7 == 1
}

/// Hints for a slot that sent `sent` (none sent: random calls), drawn with
/// a generator seeded by `salt` ([`slot_salt`]; the empty-slot count gives
/// each slot its own).
pub fn for_slot(sent: &[Sent], spec: &HintSpec, salt: u64) -> Option<HintStore> {
    if spec.kinds == 0 {
        return None;
    }
    let mut r = Rng(0x6170_7269_6f72_6921u64 ^ salt);
    // The QSO: one of the slot's standard messages between two calls.
    let qso: Vec<(u32, u32)> = sent
        .iter()
        .filter(|s| standard(s.payload))
        .map(|s| fields(s.payload))
        .filter(|&(a, _)| a != CQ_C28)
        .collect();
    let (own, other) = if qso.is_empty() {
        // Two calls (a random message's, not a CQ).
        let mut p = random_pair(&mut r);
        while p[0] == CQ_C28 {
            p = random_pair(&mut r);
        }
        (p[0], p[1])
    } else {
        qso[below(&mut r, qso.len())]
    };
    let mut pairs = Vec::new();
    for s in sent.iter().filter(|s| standard(s.payload)) {
        let (a, b) = fields(s.payload);
        if r.uniform() < spec.pair_p {
            if a == CQ_C28 {
                pairs.push([CQ_C28, b]);
            } else {
                pairs.push([a, b]);
                pairs.push([b, a]);
            }
        }
    }
    while pairs.len() < spec.pair_len {
        let p = random_pair(&mut r);
        pairs.push(p);
        if p[0] != CQ_C28 && pairs.len() < spec.pair_len {
            pairs.push([p[1], p[0]]);
        }
    }
    // The list's order must not tell the decoder which pairs are true.
    for i in (1..pairs.len()).rev() {
        let j = below(&mut r, i + 1);
        pairs.swap(i, j);
    }
    Some(HintStore {
        kinds: spec.kinds,
        own: Some(own),
        other: Some(other),
        pairs,
    })
}
