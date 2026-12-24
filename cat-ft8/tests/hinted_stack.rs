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

//! The deepest stack of a hinted host decode is at most 2 048 B more than
//! the same decode's without hints (x86-64 Linux, release build).
//!
//! Measured without reading the stack: the test runs itself again as a
//! child that, on a thread of a fixed stack size, first takes `n` frames
//! of a recursion of known size and then decodes (the slots of
//! `common::qso_slot`, a busier one and `common::whole_message_slot`,
//! plain or with a QSO's hints and a 256-entry pair list, the last with the
//! whole-message kind, whose decode runs the rival check to the end). A
//! deeper decode overflows the thread's guard page at a smaller `n`, and
//! the child dies. For each kind of decode the
//! largest `n` that completes is found by bisection; the difference of the
//! stack the recursion held at those points is the difference of the two
//! decodes' deepest stack, to one recursion frame. A control (the plain
//! decode below an extra 4 096 B frame) checks that the measurement sees
//! what it should.
//!
//! Its own test binary with no harness. A debug build's frames are not the
//! release build's, so there it only reports that it did not run; CI runs
//! it with `cargo test --release -p cat-ft8 --test hinted_stack`.

mod common;

use std::hint::black_box;
use std::process::{Command, Stdio};

use cat_ft8::decode::apriori::{ApConfig, DecodeHints, Kind, CQ_C28};
use cat_ft8::decode::{Band, CandidateScratch, Decode, DecodeConfig, DecodeList, HOST_DECODES};
use common::*;

/// The probe thread's stack.
const STACK: usize = 1 << 20;
/// The bound on the hinted decode's extra stack.
const BOUND: usize = 2_048;
/// The control's extra stack: the plain decode below a frame this large.
const CONTROL: usize = 4_096;
/// The child's environment variable: `plain N`, `hinted N` or `control N`.
const PROBE: &str = "CAT_FT8_STACK_PROBE";

/// `n` nested frames, then `f` with the bytes from `top` to the deepest
/// frame's buffer.
#[inline(never)]
fn eat(n: usize, top: usize, f: &mut dyn FnMut(usize)) {
    let buf = [n as u8; 64];
    let here = black_box(&buf) as *const [u8; 64] as usize;
    if n == 0 {
        f(top - here);
    } else {
        eat(n - 1, top, f);
    }
    black_box(&buf);
}

/// Decodes the slots (with hints if `hinted`; plain otherwise); returns
/// the a-priori decodes, and asserts with hints that one of them is a
/// whole message (so the rival check ran to the end on it).
fn decode(hinted: bool) -> usize {
    let own = DecodeHints::call("K1ABC").unwrap();
    let other = DecodeHints::call("W9XYZ").unwrap();
    let mut pairs = vec![[CQ_C28, other]; 256];
    pairs[100] = [own, other];
    let party = DecodeHints {
        kinds: DecodeHints::PARTY,
        own: Some(own),
        other: Some(other),
        pairs: &pairs,
    };
    let whole = DecodeHints {
        kinds: Kind::Full.bit(),
        ..party
    };
    let mut w = Work::new(Band::DEFAULT);
    let mut dec = w.decoder(DecodeConfig::HOST);
    let mut store = vec![Decode::EMPTY; HOST_DECODES];
    let mut scratch = Box::new(CandidateScratch::new());
    let mut ap = 0;
    let mut full = 0;
    for (mut audio, h) in [
        (qso_slot().0, &party),
        (standard_slot(24, 7, -24.0, 26.0), &party),
        (whole_message_slot().0, &whole),
    ] {
        let mut list = DecodeList::new(&mut store);
        let go = |_: cat_ft8::decode::PassEvent<'_>| core::ops::ControlFlow::Continue(());
        if hinted {
            dec.decode_passes_hinted(
                &mut audio,
                0,
                &mut scratch,
                &mut list,
                h,
                &ApConfig::HOST,
                go,
            );
        } else {
            dec.decode_passes_staged(&mut audio, 0, &mut scratch, &mut list, go);
        }
        let found = list.finish_payloads();
        ap += found.iter().filter(|d| d.apriori().is_some()).count();
        full += found
            .iter()
            .filter(|d| d.apriori() == Some(Kind::Full))
            .count();
    }
    assert_eq!(full > 0, hinted, "a whole-message decode");
    ap
}

/// The plain decode below a frame of [`CONTROL`] bytes (the measurement's
/// check).
#[inline(never)]
fn control() -> usize {
    let buf = [1u8; CONTROL];
    let ap = decode(false);
    black_box(&buf);
    ap
}

/// The child: `n` frames, then the decode, on a thread of `STACK` bytes;
/// prints `ok CONSUMED APRIORI`.
fn child(spec: &str) {
    let (mode, n) = spec.split_once(' ').unwrap();
    let mode = mode.to_string();
    let n: usize = n.parse().unwrap();
    let out = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let top = 0u8;
            let top = black_box(&top) as *const u8 as usize;
            let mut res = (0, 0);
            eat(n, top, &mut |c| {
                let ap = match mode.as_str() {
                    "control" => control(),
                    m => decode(m == "hinted"),
                };
                res = (c, ap);
            });
            res
        })
        .unwrap()
        .join()
        .unwrap();
    println!("ok {} {}", out.0, out.1);
}

/// Runs a child: `Some((consumed, apriori))` if it completed.
fn probe(mode: &str, n: usize) -> Option<(usize, usize)> {
    let out = Command::new(std::env::current_exe().unwrap())
        .env(PROBE, format!("{mode} {n}"))
        .stderr(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let w: Vec<&str> = text.split_whitespace().collect();
    match (out.status.success(), w.as_slice()) {
        (true, ["ok", c, a]) => Some((c.parse().unwrap(), a.parse().unwrap())),
        _ => None,
    }
}

/// The largest frame count with which `mode`'s decode completes: its
/// recursion's bytes and the a-priori decodes there.
fn deepest(mode: &str) -> (usize, usize, usize) {
    let (mut lo, mut hi) = (0, STACK / 64);
    let mut best = probe(mode, lo).expect("the decode completes with no extra frames");
    assert!(
        probe(mode, hi).is_none(),
        "{mode}: {hi} frames do not overflow"
    );
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        match probe(mode, mid) {
            Some(r) => {
                lo = mid;
                best = r;
            }
            None => hi = mid,
        }
    }
    (lo, best.0, best.1)
}

fn main() {
    if let Ok(spec) = std::env::var(PROBE) {
        child(&spec);
        return;
    }
    if cfg!(debug_assertions) || !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        println!("hinted_stack: not run (x86-64 Linux release builds only)");
        return;
    }
    let (n_plain, plain, ap_plain) = deepest("plain");
    let (n_hinted, hinted, ap_hinted) = deepest("hinted");
    let (_, control, _) = deepest("control");
    // One frame of the recursion.
    let frame = plain / n_plain.max(1);
    let extra = plain.saturating_sub(hinted);
    let check = plain.saturating_sub(control);
    println!(
        "hinted_stack: plain {n_plain} frames ({plain} B), hinted {n_hinted} \
         ({hinted} B), a frame {frame} B: hinted decode's extra stack {extra} B \
         (bound {BOUND} B), {ap_hinted} a-priori decodes; the control's \
         {check} B for a {CONTROL} B frame"
    );
    // The measurement sees a frame of CONTROL bytes, to a frame or two of
    // the recursion and the control's own call.
    assert!(
        (CONTROL..=CONTROL + 2 * frame + 64).contains(&check),
        "the control measured {check} B"
    );
    assert_eq!(ap_plain, 0);
    assert!(ap_hinted > 0, "the hinted decode made no a-priori decode");
    assert!(extra <= BOUND, "{extra} B over the plain decode's stack");
}
