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

//! No heap in a decode: a counting global allocator (in this test only,
//! never in the library) checks that the host presets' passes allocate
//! nothing, plain and with a-priori hints that make a-priori decodes (a whole
//! message among them, so the rival check runs), once
//! the caller's buffers exist. Its own test binary with no test harness,
//! so that no other thread allocates while it counts.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

use cat_ft8::decode::apriori::{ApConfig, DecodeHints, Kind, CQ_C28};
use cat_ft8::decode::{Band, CandidateScratch, Decode, DecodeConfig, DecodeList, HOST_DECODES};
use common::*;

/// Counts heap allocations, delegating to the system allocator.
struct Counting;

static ALLOCS: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is forwarded unchanged to `System`, which upholds the
// `GlobalAlloc` contract; the counter is a plain atomic.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn main() {
    let (s, _) = qso_slot();
    let (whole_slot, _) = whole_message_slot();
    let own = DecodeHints::call("K1ABC").unwrap();
    let other = DecodeHints::call("W9XYZ").unwrap();
    let mut pairs = vec![[CQ_C28, own]; 256];
    pairs[200] = [own, other];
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
    let whole = DecodeHints {
        kinds: Kind::Full.bit(),
        ..party
    };
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    let mut store = vec![Decode::EMPTY; HOST_DECODES];
    let mut scratch = Box::new(CandidateScratch::new());
    let mut audio = s.clone();
    // The last: a whole message, accepted after the rival check's full walk.
    for (name, slot, hints, want) in [
        ("plain", &s, None, None),
        ("party to the QSO", &s, Some(&party), Some(Kind::Qso)),
        ("monitoring", &s, Some(&monitor), Some(Kind::Pair)),
        (
            "a whole message",
            &whole_slot,
            Some(&whole),
            Some(Kind::Full),
        ),
    ] {
        audio.copy_from_slice(slot);
        let mut list = DecodeList::new(&mut store);
        let go = |_: cat_ft8::decode::PassEvent<'_>| core::ops::ControlFlow::Continue(());
        let before = ALLOCS.load(Ordering::Relaxed);
        match hints {
            Some(h) => {
                dec.decode_passes_hinted(
                    &mut audio,
                    0,
                    &mut scratch,
                    &mut list,
                    h,
                    &ApConfig::HOST,
                    go,
                );
            }
            None => {
                dec.decode_passes_staged(&mut audio, 0, &mut scratch, &mut list, go);
            }
        }
        let allocs = ALLOCS.load(Ordering::Relaxed) - before;
        let found = list.finish_payloads();
        let ap: Vec<Kind> = found.iter().filter_map(|d| d.apriori()).collect();
        assert_eq!(allocs, 0, "{name}: {allocs} heap allocations in the decode");
        assert_eq!(ap.first().copied(), want, "{name}: a-priori decodes {ap:?}");
        println!(
            "{name}: {} decodes ({} a-priori), no heap",
            found.len(),
            ap.len()
        );
    }
    // The counter counts.
    let before = ALLOCS.load(Ordering::Relaxed);
    drop(std::hint::black_box(vec![0u8; 16]));
    assert!(ALLOCS.load(Ordering::Relaxed) > before);
}
