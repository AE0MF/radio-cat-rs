# cat_ft8 — task plan

Commit references: 0f0341c, 23742aa, 5903527, ec72aa0 and 043e7d8 were
local measurement commits and were never published; where these notes
cite one, the text records what it held and what it measured.

## Goal

A new workspace crate `cat-ft8`: FT8 implemented from the published
protocol (Franke, Somerville, Taylor, QEX July/August 2020). This step is
the encoder: message pack/unpack, CRC-14, LDPC (174,91), tone mapping and
GFSK synthesis. Decoding follows later in the same crate, after its own
plan is approved.

## Current Phase

Phase 1 (encoder) committed on `feat/cat-ft8`; ADR 0024 accepted
2026-10-26. Phase 2 (single-pass decoder): D1–D10 committed (D11, the
comparison with an external reference decoder, is not part of this
repository's CI). Review of the whole decoder done; fix round D12 (A and
B, results identical) approved by the maintainer 2026-10-27, then up to five
optimisation passes (C). Phase 3 (single-pass changes that alter
results, E0–E4) done. Phase 4 (subtraction and further passes): plan
approved; S0 and S2 done (stopped at Checkpoint S2); S1 not needed (S2
measured the sub-sample timing residue at −53 dB at worst); S3 next,
not started. Sensitivity programme (2026-11-09): N1 accepted 2026-11-10
(C = 84b03d9; every criterion passed) and merged by fast-forward
(79ba424); findings.md "N1", ADR 0024 amended 2026-11-10. N2 accepted
2026-11-16 by the maintainer's decision (C = adef925; the rows that
failed as written are listed in "Acceptance result" under N2) and
merged by fast-forward; findings.md "N2". `spread-a1`
is now a standing spread set: every later round that changes results
runs it (host and small) under the rule in N1's "On PASS". Next round:
N2, planned 2026-11-11 (section "N2"; not started), then N3 and N4.

## Hard constraints

- No WSJT-X source (GPLv3) is read or used. WSJT-X `ft8sim`/`jt9` are
  black-box test oracles only, never linked or needed to build or test.
- `ft8_lib` (MIT) may be studied; anything taken is credited in source and
  in `cat-ft8/NOTICE`.
- `#![no_std]` core: no allocation, no threads, `f32` only. Must build for
  `thumbv8m.main-none-eabihf` with `--no-default-features`.
- Deterministic output on every platform.
- No local crate dependencies; nothing radio-specific; no device audio.
- Apache-2.0 header on every file; package fields `.workspace = true`;
  MSRV 1.75.

## Encoder steps (done)

1. [x] Crate skeleton, features (`std` default, `profile`), workspace member.
2. [x] Message packing/unpacking: types 0.0, 0.1, 0.5, 1, 2, 4.
3. [x] CRC-14, LDPC (tables from ft8_lib), Gray/Costas tone mapping.
4. [x] GFSK waveform into a caller buffer; WAV writer; `cat-ft8-encode`.
5. [x] Tests: unit tests per stage; black-box vectors from `ft8sim`.
6. [x] `profile` feature: stage CPU time, memory account; bench example.
7. [x] ADR 0024, NOTICE, README/CLAUDE.md/ADR index, CI steps.

## Fix round (approved 2026-10-25)

Encode-stage algorithms (CRC, LDPC, tone mapping) stay as they are: their
results must not change. The waveform changes deliberately (sine table).

1. [x] Planning: this list, `findings.md` (black-box discoveries moved
       there), `progress.md` note that review was retroactive.
2. [x] `CallTable` recency: last-seen counter refreshed on re-hearing,
       evict the oldest; regression test (K1ABC, W9XYZ, K1ABC, G4ABC).
3. [x] Side-effect-free parsing: parse returns fields and the calls to
       remember; `pack()` remembers once, on success. Remove the double
       parses, the output-slicing in `write_c28`, the duplicate
       `parse_c28_call`, the `MAX_WORDS + 1` sentinel.
4. [x] API hygiene: `Error` `#[non_exhaustive]`; reserved types →
       `InvalidPayload`; `unpack` rejects a standard-call value `pack`
       would never produce (round-trip check).
5. [x] Type 5 (EU VHF contest): pack and unpack, verified black-box.
6. [x] Pulse table in flash: generated `static` half table (symmetry),
       test regenerates it bit-for-bit; remove `EMPTY`/`init`/`ready`/
       `NotInitialized`; no `Clone` of large values.
7. [x] Sine from the u32 phase: f32 quarter-wave table with
       integer-indexed linear interpolation (table regenerated in a test);
       ramp from the same routine. No `f64` anywhere in the core; `libm`
       becomes a dev-dependency.
8. [x] Streaming synthesizer: `Synth` holding phase and sample index,
       `fill`/`mix` into caller blocks, per-sample phase and envelope
       exposed for a later subtraction reference; `synthesize` built on
       it; symbol-outer loop; block-rendering doc example.
9. [x] Robustness: saturating start arithmetic; reject non-finite dt and
       amplitude; top-tone check at `7·Δf`; `wav.rs` checked arithmetic.
10. [x] Determinism pinned: golden FNV-1a hashes of a waveform and a full
        slot for several messages, asserted in tests (Linux and Windows
        CI); document the IEEE round-to-nearest assumption.
11. [x] Simplicity: profiling code moves from the library into the bench
        example (library keeps `pub const` sizes); AWGN moves from the
        binary into an example.
12. [x] Property tests: seeded round trips per supported type; random
        payload fuzz (`unpack` never panics; repack equals the payload
        except listed non-canonical cases). Random `ft8sim` vectors for
        types 4, 0.0, 0.5, 0.1, 2, 5 and type 1 with /R, /P, hashes, CQ
        modifiers and wide reports (generator kept outside this repo; data
        copied in).
13. [x] Embedded link check: a tiny `#![no_std] #![no_main]` binary with
        no allocator that encodes and synthesizes, built for thumbv8m in
        CI; CI fails if it references `__aeabi_d*`; flash size and stack
        sizes recorded. Drop the nested-cargo test.
14. [x] Docs and CI: intra-doc links valid with and without default
        features (`cargo doc -D warnings` in CI); clippy with all features
        and host `--no-default-features` tests in CI; ADR 0024 and NOTICE
        updated (scope rationale, provenance, `thiserror`, determinism,
        type 5, future API growth, decoder unpack order); README test
        count; CLAUDE.md planning list; test data mode 644.
15. [x] Verify: all tests, clippy variants, fmt, docs, thumbv8m release
        build; jt9 decode check on the new waveform; golden hashes.

## Cleanup addendum (within the approved fix-round plan, 2026-10-25)

No change to encode algorithms or waveform output: golden hashes must stay
the same. Optimisations stay for later results-identical passes.

C1. [x] Link check reaches every public waveform entry point
        (`Placement::slot`, `synthesize` at a negative start, `Synth::mix`,
        `skip`, `fill_phase`); negative test (f64 in `synthesize` must
        fail); ADR 0024 §3 states exactly what is covered; `check.sh` runs
        clippy and fmt --check on the check program.
C2. [x] Colliding-call lookup test uses a real 10-bit collision and
        asserts it, then newest-wins; dead code removed.
C3. [x] `tests/properties.rs`: specific reasons only (no blanket type-4
        CQ excuse), no empty `if`, public constants instead of numbers;
        fuzz repack check also for types 5, 0.1 and non-CQ 4 by seeding
        the table with calls whose hashes match.
C4. [x] Random vectors the oracle printed no text for: still assert bits
        and symbols.
C5. [x] Pin the `libm` dev-dependency exactly.
C6. [x] Wording: sine error below 4e-7; `Synth` about 100 bytes;
        determinism stated as IEEE-754 binary32 round-to-nearest in README
        and lib.rs; `fill` vs `mix` sign of zero.
C7. [x] `STATIC_TABLE_BYTES` from the actual statics (linked ones only).
C8. [x] Licence headers on `check.sh`, `link.x` and generated tables.
C9. [x] `Synth` derives `Clone`.
C10. [x] Bench reports pack with `NoHashes` and `CallTable::remember`
         (hit, miss with eviction) separately.
C11. [x] Plan "Later": field-level payload API; black-box recovery of the
         Field Day and RTTY Roundup tables.
C12. [x] Provenance wording: ft8_lib encoder consulted; hash multiplier
         taken from ft8_lib if the paper does not print it.
C13. [x] Dates corrected to 2026-10-25.
C14. [x] README line wrap and stale Windows sentence.
C15. [x] Black-box question: does `<K1ABC>` resolve after `K1ABC/R` or
         `K1ABC/P` was heard? Match WSJT-X or document the difference.
C16. [x] Remove the stray `cat-ft8/embedded-check/target/`.

## Optimisation passes (results identical; at most 5; 2026-10-25)

Each pass changes one thing for CPU or memory. A pass is kept only if
every vector test (bits and symbols), the property tests and the golden
waveform hashes are unchanged, and its target figure (median of 3
`encode_bench` runs, or table/stack/link-check bytes) improves by more
than 3% with nothing else worse by more than 3%. Otherwise it is reverted
and recorded as rejected. Stop after two passes in a row under 3%.
Every pass: tests, clippy, fmt, `embedded-check/check.sh`.

Baseline (release, median of 3): symbols 300 ns, pack 325 ns (NoHashes
139), remember 32 ns hit / 87 ns miss+evict, crc 130 ns, ldpc 131 ns,
waveform 0.765 ms/slot (0.739 in blocks); tables 17 055 B, working 400 B,
synth 104 B, call table<64> 1 552 B, heap 0. Self time: `symbols::map`
19.8%, `Synth::mix` 12.9%, `CallTable::remember` 12.6%, `Synth::fill`
12.5%, `crc::append_crc` 8.8%, `normalize` 5.9%.

T1. [x] Codeword as one contiguous MSB-first 174-bit word; tones read 3
        bits at a time; Costas copied with `copy_from_slice`; data
        positions from one source of truth.
T2. [x] CRC-14 from a `const` 256-entry `u16` table, a byte at a time.
T3. [x] (rejected) `CallTable::remember`: duplicate and oldest search in one pass;
        `seen` as `u32` (with a renormalising clock so order never wraps).
T4. [x] `PULSE_HALF` stored from its first non-zero sample; index
        clamped (less flash, fewer multiply-adds by zero).
T5. [x] (rejected) Best remaining hot spot after re-profiling: the call
        table's memory (`seen` as `u32`, two-pass search kept). Sine padding
        and the ramp division were judged under 3% from the profile.

## Follow-up to the optimisation passes (2026-10-26)

Output stays bit-identical (golden hashes, vectors, properties).

F1. [x] `Codeword::bits(start, 0)` returns 0 (was a 128-bit shift); test
        every length 0..=32 at every legal start against `bit()`;
        `bits` becomes `pub(crate)`; optional `[u64; 4]` padding word.
F2. [x] CRC table counted in `STATIC_TABLE_BYTES` (`pub(crate) static`),
        with a check that fails if a table is added uncounted.
F3. [x] `crc14_bits` test-only; `crc14` doc link fixed.
F4. [x] Const asserts on the frame layout (Costas at both ends, 3 × 58 =
        174).
F5. [x] Waveform loop as three fixed ranges per symbol (current +
        previous, current only, current + next), same addition order;
        const assert that at most two pulses overlap; doc fixed; measured
        once.
F6. [x] progress.md corrections (table bytes; the T4 ldpc swing).
F7. [x] (optional) `encode_bench` single-stage mode for instruction
        counts.

## Phase 2: decoder (single pass) — PLAN, revised (2026-10-26)

Design decisions are in ADR 0024, "Proposed amendment: single-pass
decoder" (accepted at D0 with its estimates; measured memory, flash,
stack, rate and cost figures replaced them on 2026-10-27). Sizing notes are in findings.md. One task at a
time, test first; each task ends with tests, clippy (four
configurations), fmt, docs, the bare-metal link check (from D2 on, grown
each step) and a progress entry. Architect checkpoints are marked ◆;
the maintainer decides at ◆◆.

### Scope

In: slot framing and a block-fed spectrogram front end, Costas sync
search with local-maximum suppression, single-symbol soft bits, LDPC
belief propagation, CRC check, all-zero rejection, unpacking (or payloads
only), frequency / time / SNR estimates, a capacity-limited decode list in
a defined order, a JSON-lines decode command, and the link check.

Out (each needs its own plan later): signal subtraction and further
passes, multi-symbol block detection, ordered-statistics decoding,
a-priori decoding, decoding before the slot ends, Field Day and RTTY
Roundup unpacking.

Single-pass headroom, also later and each measured as its own change:
sum-product versus min-sum (whichever D6 does not choose), more message-
passing rounds and candidates, per-bin noise normalisation, window
choice, and sub-grid time and frequency refinement. The first measured
result is expected near the external reference decoder's single-pass
level, not above it.

### Decisions this plan rests on (details in the ADR draft)

- **Geometry.** Row k is the 3 840-sample Hann window over samples
  [240 + 960k, 240 + 960k + 3 840), k = 0..184 (184 rows). The 240-sample
  origin puts dt = 0 symbol centres exactly on the row grid (a zero origin
  leaves them a quarter hop off). Frequency bins are 3.125 Hz.
- **Time offsets.** Every symbol centre has a row for dt ∈
  [−0.40, +1.76] s (the sample extent alone would allow [−0.48, +1.84] s;
  the row centres are what count). The search covers dt ∈ [−2.5, +2.5] s: outside the
  full-fit range, symbols that fall outside the rows are absent — not
  scored in sync, and their bits are erasures (LLR 0). A candidate needs
  at least two of the three Costas arrays inside the rows. Scores are
  normalised exactly in integers: the summed score of the n arrays
  present (n = 2 or 3) is multiplied by 6 / n (× 3 or × 2), so partial and
  full candidates compare on one scale.
- **Band** = the base (tone 0) frequencies searched: default 100–3100 Hz
  (961 base bins). The stored spectrum covers the band plus the 43.75 Hz
  above the top base frequency and one guard bin: 976 bins.
- **Levels.** 8-bit log-magnitude (0.5 dB steps) by default. A 16-bit
  option is kept only if it measurably improves decoding at the D3
  checkpoint; otherwise there is one configuration. Level type is a
  sealed trait (`u8`, `u16`).
- **Workspace.** One caller-owned workspace (spectrogram slice and
  front-end buffers, all borrowed, const-constructible). Across a slot
  boundary the caller buffers the next slot's first samples in a short
  FIFO while `decode`/`finish` run, then feeds them. Host: 2 s FIFO,
  128 decodes. Small target: see open question 2.
- **Slot framing.** `start_slot()` resets the front end (rows filled = 0)
  and keeps nothing else: decodes have already been handed to the caller,
  and the call table is the caller's. `skip(n)` advances over a gap
  (missing samples are zeros, counted); `rows_filled()` reports progress;
  decoding a partial slot is allowed and treats missing rows as absent.
  Non-finite samples are replaced by 0.0 and counted in the report.
- **Text and call table.** Decode entries hold no text (payload, type,
  frequency, time offset, SNR, sync score, candidate index, hard-error
  count, message-passing rounds: about 40 B). Text is rendered by
  `finish` into caller storage through a callback, using the caller's
  `CallHashes`, which persists across slots and may be shared with
  transmitting. `finish_payloads` returns payloads without unpacking.
- **Later audio input** (subtraction, block detection) gets its own,
  additive entry point; `decode_candidate` keeps its signature.
- **Determinism contract.** Candidates are ordered by integer sync score
  (descending), then row, then base bin. `decode_candidate` fully
  re-initialises its scratch and includes refinement and SNR; it is a pure
  function of the spectrogram and the candidate. `finish` takes results
  indexed by candidate index and processes them in index order: all-zero
  rejection, duplicate removal (lowest index kept), truncation to
  capacity, then unpacking on one thread. `decode()` is defined as
  `find_candidates`, then `decode_candidate` for each candidate in order,
  then `finish`, and a test checks they are identical. Output is
  identical for the same samples, configuration and starting call-table
  state, on IEEE-754 binary32 round-to-nearest platforms without
  flush-to-zero.
- **False-decode guards.** The all-zero codeword (which passes CRC with
  zero initial value and every parity check) is rejected. Each decode
  records its hard-error count and message-passing rounds for later
  gating.
- **Command output** (`cat-ft8-decode`, format version 0, documented in
  the crate): one JSON object per decode, `{"freq": Hz, "dt": s, "snr":
  dB, "message": "..."}`, where `freq` is the tone 0 frequency, `dt` the
  start relative to the nominal 0.5 s and `snr` the 2500 Hz SNR. Only
  unpacked decodes by default. `--raw` adds payloads that did not unpack,
  as `"payload"` (hex), `"type"` and `"unpacked": false`. `--profile`
  adds one `{"profile": {...}}` line.
- **Time budget** = the profile's total from the first `feed` of a slot
  to the return of `finish`, excluding file I/O and one-time start-up,
  single-threaded; the host CPU is named in results.

### Steps (TDD, one at a time)

D0. [x] ◆◆ Plan and ADR amendment accepted (with estimates) by architect
    and maintainer (2026-10-26).
D1. [x] Deterministic numeric helpers: `log2` from IEEE bits plus a fixed
        polynomial, with a power floor (no subnormal reaches it); tests
        against `libm` (tolerance) and pinned bit patterns.
D2. [x] FFT: 1 920-point complex mixed-radix, in place with a static
        digit-reversal table, plus the real split for 3 840 samples;
        static twiddle, real-split and window tables (generator test,
        bit-exact); accuracy against an f64 DFT in tests; no allocation.
        Bare-metal link check starts calling it.
D3. [x] Front end and slot framing: `start_slot`, `feed` (f32 and i16),
        `skip`, `rows_filled`, non-finite sanitising, log levels into the
        caller's spectrogram; tests: tone lands in the right bin, row
        origin (dt = 0 on grid), block-size invariance (1, 7, 960, 1 921,
        whole slot), gaps, slot end, partial slot, memory sizes; 8-bit
        versus 16-bit measured on synthetic slots.
    ◆ Checkpoint: measured memory table; level-width decision.
      (Reached 2026-10-26; reviewed: proceed after a fix-up.)
D3a. [x] D3 fix-up: non-finite samples counted in the first 240 too;
         finite input clamped to ±2¹⁶ (counted); `power_spectrum`,
         `FftBuffer` and `WINDOW` crate-private (the link check's `.bss`
         then shows the real configuration); `row()` returns `Option`,
         levels readable through `&self`; one public level width (8-bit),
         `u16` only for tests and the `profile` bench as the D6 baseline;
         input-level documentation (−127.5…0 dB relative to full scale,
         no enforced minimum) and counters for levels at the floor and at
         the top.
D4. [x] Sync search: integer Costas score over the half-symbol,
        half-bin grid; dt ±2.5 s with partial sync (≥ 2 Costas arrays
        present, score × 6 / n); 3 × 3 local-maximum suppression on a
        rolling three-row score buffer before top-K, with the tie rule:
        a point is kept if its score is ≥ every neighbour that comes
        later in (row, bin) order and > every neighbour that comes
        earlier, so a plateau of equal scores keeps its first point;
        neighbours outside the grid (before the first or after the last
        time position, below or above the band) impose no condition;
        deterministic order; minimum score; truncation count; tests:
        encoder-made signals at random offsets found at the exact grid
        point, edges of the dt range, a strong signal beside weak ones
        (every weak one still a candidate), plateaus (flat 1 × 2, 2 × 1,
        2 × 2 and L-shaped regions keep exactly their first point; a
        plateau at a grid edge).
D5. [x] Soft bits: single-symbol max-log metric (QEX §6, N = 1), Gray
        demapping, variance normalisation, erasures for absent symbols;
        tests: noise-free → every sign right; erased symbols give LLR 0.
        Review checklist (D5 and D6): every argmax or hard decision on
        8-bit levels splits ties without bias (no systematic first-index
        win), and soft bits are zero on ties; stack measured
        (`check.sh --stack`) at every checkpoint from D4 on.
D6. [x] LDPC belief propagation over the parity-check table, per-thread
        scratch, round limit, early stop on zero syndrome, CRC check,
        all-zero rejection, hard-error count; check-node rule chosen by
        measurement (sum-product with rational approximations versus
        normalised min-sum); tests: random codewords with noise,
        error-correction counts, no false CRC passes on random input, the
        all-zero codeword rejected.
    ◆ Checkpoint: D4–D6 on synthetic slots.
D6a. [x] D6 checkpoint corrections: a direct `hard_decide` tie test (all-zero input
         gives `hard[i] == i % 2`; −0.0 is a tie); `hard_errors` counts
         only bits whose soft value is not 0 (documented);
         `CheckRule::MinSum` fieldless with `const ALPHA: f32 = 0.75`;
         `PARITY_CHECKS` counted in a decoder-level `TABLE_BYTES`
         (`DECODE_COUNTED`); `exp2` coefficients E2–E7 pinned by bit
         pattern. Then all checks; stop for the D4–D6 commit.
D6b. [x] Delete the 16-bit level type in its own change (bench `levels`
         mode removed; sealed `Level` with `u8` only), after go-ahead.
D7a. [x] Decoder API and merge: borrowed workspace, split API, `finish`
         and `finish_payloads` keyed by candidate index, `DecodeReport`
         (candidates found / kept / decoded / rejected, truncation,
         sanitised samples), `decode()` ≡ the split calls (tested).
D7b. [x] Refinement and SNR: frequency and time refinement on the grid
         neighbours, SNR estimate in 2500 Hz calibrated on synthetic
         slots of known SNR.
    D7 design (2026-10-26, after the D6 checkpoint decisions):
    - `DecodeConfig { rule, max_rounds, llr_scale, min_score, candidates }`
      with `HOST` (sum-product) and `SMALL` (min-sum, provisional until
      instruction counts) presets; LLR scale 4, 30 rounds, 200
      candidates. `Error::InvalidConfig` for a bad configuration.
    - `Decoder<'a>`: borrows the front end, levels, sync scratch and
      candidate list (checked against the band and configuration);
      forwards `start_slot`/`feed`/`feed_i16`/`skip`/`rows_filled`.
      Split API: `find_candidates(&mut self)`, then
      `decode_candidate(&self, index, &mut CandidateScratch)` (pure, any
      thread), then `DecodeList::push(index, &result)` in index order
      (out of order is an error) or `merge(&results)`; `decode()` is
      exactly those calls. `DecodeList` borrows the caller's `[Decode]`:
      duplicate removal (lowest index kept), truncation counted.
      `finish` unpacks into a callback with the caller's `CallHashes`;
      `finish_payloads` returns the entries.
    - `Decode`: payload, message type, frequency, dt, SNR, sync score,
      candidate index, hard errors, rounds. `DecodeReport`: candidates
      found/kept/dropped, decoded, duplicates, all-zero rejected, CRC
      failures, not converged, decodes truncated, rows filled, sanitised
      / clamped / skipped samples, floored / top levels.
    - `CandidateScratch { llr, bp }`, const-constructible, one per worker.
    - `sync`, `soft` and `bp` become crate-private; public only with
      `profile` (benches). `Candidate`, `CheckRule` and `BpFailure` stay
      public through re-exports.
    - D7b: sub-grid offsets from the sync scores of the four grid
      neighbours (parabolic, clamped to ±½ step); soft bits from power
      interpolated at the refined position (measured against the grid
      soft bits; kept only if better); frequency and dt from the refined
      position. SNR: signal power on the decoded tones (re-encoded
      payload) against a local noise reference — the median level of the
      bins just outside the signal over its rows — in 2500 Hz;
      calibrated and checked by frequency on white and on shaped
      (non-white) noise.
    ◆ Checkpoint: API, merge and estimates.
      (Reached 2026-10-26; reviewed: proceed after D7c.)
D7c. [x] Before the API freeze: `push` rejects `Ok(d)` whose candidate
         index differs from `index`; `#[non_exhaustive]` on `DecodeReport`,
         `Decode` and `BpFailure`; `DecodeConfig` gains const `with_*`
         setters (decision: callers build from `HOST`/`SMALL` with
         setters, so later fields are not breaking; the fields stay public
         for reading); `const fn` `Decoder::sync_scratch_len`,
         `Band::base_bins` and `sync::scratch_len`, and the link check
         sizes its statics from them; document that feeding after
         `find_candidates` leaves the candidates stale until `start_slot`
         or a new search; exact counters (a repeat of a truncated payload
         is a duplicate; `decoded` = distinct decodes) if free in memory,
         otherwise `decoded` documented as an upper bound after
         truncation; SNR documented as against local noise (it can differ
         from figures against a band-wide noise reference near passband
         edges); ADR drift (merge does rejection, dedup and truncation;
         `decode()` excludes `finish`; capacities are consts; the
         level-to-power table in the rule-3 tables list); the misplaced
         Hann doc comment in `fft/tests.rs`; tests: `DecodeConfig::SMALL`
         end to end in the split/determinism test, multi-chunk `merge`.
D8 notes (2026-10-26, from the D7 review; not started):
    - SNR in busy slots: neighbours fill the reference bins, so crowded
      slots read 1.5–2.5 dB low with outliers far lower. Make the
      reference robust (a lower quantile corrected for the exponential
      distribution, a wider reference, or a band-wide low-percentile
      fallback when the reference is busy); test with a neighbour 30–60 Hz
      away.
    - SNR tests on a steep passband (e.g. 600–1 600 Hz at −6 dB, about
      44 dB down by 2 kHz).
    - Add to the D8 tests: overlaps 10–30 Hz apart; partial, late and
      early decode; workspace reuse; two alternating workspaces;
      repeatability with a seeded call table; the bulk noise-only and
      carrier-plus-noise jobs.
    - No further tuning against crowded multi-signal performance (that is
      subtraction work, later).
    D8 design (2026-10-26):
    - Busy-slot SNR: the noise reference becomes a low quantile of the
      reference levels, corrected for the exponential distribution
      (as built: each side's lower octile over 24 bins, 25–100 Hz from
      the signal, sides averaged; measured against pooled and in-band
      alternatives, see findings); checked on white and shaped noise; measured before
      and after on busy synthetic slots (bench mode `busy`); tests with a
      neighbour 30–60 Hz away and on a steep passband (one-pole sections
      giving about −6 dB at the band edges of 600–1 600 Hz and about 40 dB
      down by 2 kHz). SNR is computed after decoding, so decode rates
      must not change (checked: the sweep reproduces exactly).
    - `tests/decode.rs` (integration, public API, debug-build sized,
      slots spread over threads; inputs from the encoder and `libm`
      noise, which is the same on every platform): pinned rate floors
      for `HOST` and `SMALL`; golden decode hashes (FNV-1a over every
      output field's bits, the text and the report) for both
      configurations; overlaps 10–30 Hz apart; early and late signals;
      partial input and decoding before the slot ends; input that starts
      late (`skip`); workspace reuse and two alternating workspaces;
      repeatability with a seeded call table.
    - `tests/decode_bulk.rs` (`#[ignore]`, release, its own CI job):
      thousands of noise-only and carrier-plus-noise slots, zero decodes,
      for both configurations.
    - D8b: an `ubuntu-24.04-arm` job running `cargo test -p cat-ft8`
      (golden waveform and decode hashes). Linux and Windows already run
      the workspace tests, so the decode hashes run there too.
D8. [x] WSJT-X-free end-to-end tests with the encoder and seeded noise:
        SNR sweep with pinned rate floors; noise-only slots (thousands,
        release build, separate CI job) including carrier-plus-noise
        slots, with zero decodes; non-overlapping and overlapping (10–30 Hz
        apart) signals; dt and frequency ranges; partial and late input;
        block-size and thread-count invariance; golden decode output hash
        on Linux and Windows CI.
D8b. [x] CI: a new `ubuntu-24.04-arm` (aarch64) job running
         `cargo test -p cat-ft8` (golden waveform and decode hashes; the
         bulk noise-only test stays in its own job), so the determinism
         promise is checked on a second architecture.
D9. [x] `cat-ft8-decode` (std): reads a 12 kHz mono 16-bit WAV; output as
        above; format documented as version 0; JSON written by hand with
        string escaping (`serde_json` stays a dev-dependency); tests parse
        the output with `serde_json`.
D10. [x] Link check final form: decoder fed a synthesized slot in blocks
         from a static workspace, no allocator, no f64 helpers; flash,
         `.bss` and stack reported.
    D9/D10 design (2026-10-26):
    - `wav::read_wav` (std): RIFF/WAVE, PCM 16-bit (format 1 or
      extensible with the PCM subtype); returns rate, channels and
      samples; unknown chunks skipped (odd sizes padded); clear errors for
      anything else. The command requires 12 000 Hz mono and says so.
    - `cat-ft8-decode FILE.wav [--config host|small] [--raw] [--profile]`:
      feeds the first 180 000 samples in 1 920-sample blocks (a shorter
      file is a partial slot; samples past 15 s are ignored), decodes with
      the split API (to time each stage; identical to `decode()`), unpacks
      with a 64-call table. Output format version 0, one JSON object per
      line: `freq` (Hz, 0.1), `dt` (s, 0.01), `snr` (dB, integer),
      `message`, `candidate`, `hard_errors`, `rounds`, `score`; `--raw`
      adds lines for payloads that did not unpack (`payload` hex of the
      10 bytes, `type` "i3.n3", `error`, `"unpacked": false`); `--profile`
      adds one `{"profile": {...}}` line (`format`, `config`, per-stage
      `*_seconds`, `*_bytes` memory with `peak_bytes`, every report
      count). JSON by hand with escaping (unit-tested); the format is
      documented in the crate docs and the ADR.
    - D10: the link check builds two images — `small` (Band::SMALL,
      DecodeConfig::SMALL, 64 decodes; default) and `host` (Band::DEFAULT,
      DecodeConfig::HOST, 128 decodes) — the check-node rule is a run-time
      field, so both rules are linked in either image — and reports flash (`.text` + `.rodata`), `.bss` and stack for
      each.
D11. [x] Measurement against an external reference decoder on synthetic
         slots across SNR, time offset, frequency, crowding and fading
         (external harness); profile and memory; ADR amendment updated
         with measured values.
         Done 2026-10-27: run outside this repository (an external
         benchmark on synthetic slots); figures in the ADR.
    ◆◆ Results to the maintainer; then optimisation passes under the existing
       rules (results identical, at most five).

### Decisions by the maintainer (2026-10-26, at approval)

1. **Microcontroller timing:** QEMU (an MPS2 Cortex-M33 model) for
   instruction counts now; no microcontroller speed claims until measured
   on a board, chosen later.
2. **Slot boundary on a 256 KiB part:** the small configuration plus a
   1 s i16 FIFO, with a 1 s microcontroller decode budget.

## D12: fix round after the decoder review (approved 2026-10-27)

Every item leaves decode results identical: golden decode hashes, pinned
rate floors, the bulk test and the golden waveform hashes are checked
after each item. An item that would change results stops the round and
is reported instead (expected exception: stronger golden-slot asserts may
expose a false decode, which is reported).

A. Required:
A1. [x] MSRV: `frontend.rs` `x.abs()` (core `f32::abs` needs 1.85) →
        comparisons; CI step `cargo +1.75 build -p cat-ft8
        --no-default-features` (library on the MSRV).
A2. [x] Provenance: `NOTICE` and the crate docs name the decoder stages
        for which `ft8_lib` was consulted (spectrogram oversampling, sync
        scoring, soft-bit normalisation, belief-propagation decoder; no
        function translated); ADR provenance table: 2× oversampling
        consulted, a row for the `math` helpers (log2, exp2), soft bits
        "scaled by mean magnitude".
A3. [x] Crate docs state the decode determinism condition.
A4. [x] ADR memory/flash table with measured values; measured rate and
        cost evidence recorded generically (external benchmark on
        synthetic slots; reference-decoder comparison outside this
        repository; CPU named); the host time budget states its statistic
        and load, and that it has no margin today.
A5. [x] Docs drift: README, CLAUDE.md, Cargo `description` and feature
        comments cover the decoder; profile-exposed modules marked
        unstable; `Decode::snr_db` (25–100 Hz); `Error` doc; decode bench
        header; `merge` doc; α 0.75 tie-break stated; comment that
        `Payload::from_bits(..)` after the CRC cannot fail; plan wording
        (Current Phase, D10 rule wording, D11 not part of CI); a `Decoder`
        lives across the whole slot; BP stopping at the first CRC-failing
        codeword added to the later single-pass list.
A6. [x] Tests: golden slots assert exactly the transmitted decodes per
        configuration and none on the carrier slot; `feed_i16(x)` equals
        `feed(x / 32 768)`; bulk run adds strong carriers, clipped
        full-scale noise, very low-level noise and impulsive noise;
        `llr_scale` bounded (0 < s ≤ 1 000) with a test.
A7. [x] CLI: `--config small` uses `Band::SMALL` and `SMALL_DECODES` and
        the profile reports band and capacity; `--help` prints usage to
        stdout and exits 0; the WAV reader reads only the chunks it needs
        and at most the samples asked for.
B. Simplicity:
B8. [x] Delete the `Level` trait and generics (`u8` levels only).
B9. [x] One per-symbol soft-bit fill and a shared metric-and-scale tail;
        `DATA_SYMBOLS` (= 79 − 21) instead of the literal 21.
B10. [x] Belief propagation reads a const 0-based check table with
         degrees, derived at compile time from `PARITY_CHECKS`.
B11. [x] One `classify` helper for sample sanitising and clamping in
         `Spectrogram::take`.
B12. [x] `Debug` for `Spectrogram` and `Decoder` without the buffers; the
         decode bench counts rounds only for converged candidates.
B13. [x] Profile split: refinement, soft bits, belief propagation and SNR
         timed separately (a stage callback on the candidate decode, used
         by `cat-ft8-decode --profile`).
D12a. [x] Cleanup after the D12 re-review (results identical except a
          new pinned golden entry): `Stage` matched exhaustively with
          `Stage::ALL` and `name()` (no catch-all; documented as for
          timing); `CHECKS`/`DEGREES` static; a third golden entry for the
          real small setup (Band::SMALL, SMALL, 64 decodes) with exact
          count and hash, the existing "SMALL" entry renamed min-sum on the
          default band, golden doc lines fixed; ADR/plan (D11 done outside
          this repository, stale plan line, flash figure with toolchain,
          time-budget sentence per process with parallel load as an upper
          bound, long lines, D12 sizes in findings, bulk-seed note);
          `NOTICE` names ADR 0024 not a path; stale 25–50 Hz test comment;
          bench prints n/a when nothing converged. Then all checks and the
          bulk run; then local commits by topic on `feat/cat-ft8`
          (authorised), no push.
C (after re-review, not in this round): up to five optimisation passes
with identical results, starting with radix-specific FFT butterflies.

## C: decoder optimisation passes (approved 2026-10-27)

Up to five passes, one change each, results bit-identical. Per pass:
`cargo test -p cat-ft8` (golden waveform and decode hashes, floors), the
external identity check on the crowded and sweep synthetic sets against
the d47eb5f baseline runs (`--identical`) and the golden-slot check. A
pass is kept only if its targeted CPU (a stage time from `--profile` or
`decode_bench cost`) or memory improves by more than 3% and nothing else
worsens by more than 3%, judged by interleaved A/B runs with a
loop-aligned build, and per-stage instruction counts (`perf stat -e
instructions:u` on a single-stage bench mode) where placement noise is
in doubt. Stop after two passes in a row under 3%. Rejected passes are
reverted and recorded. Each kept pass is its own local commit. Early
stopping or round caps change results and are not passes.

Candidates in profile order, decided from the baseline profile:
P1. [x] Belief propagation inner loops (same operations in the same
        order): layout, bounds checks, hoisting, the static check tables.
        Kept: sum-product check updates over fixed eight lanes with
        branch-free `exp2`/`log2` selects, so they vectorise; BP −35.5%.
P2. [x] FFT: radix-specific butterflies with incremental twiddle
        indices instead of the generic small DFT with a modulo per term,
        only if the rounding is identical. Radix-specific butterflies
        would change rounding (the table's quarter-turn twiddles are not
        exactly ±1, ±i), so only the incremental indices were tried:
        rejected, feed −2.9% (instructions −4.3%).
P3. [x] Belief propagation: swap the two total buffers by reference
        instead of by content. Rejected, BP −0.5%.
P4–P5. [x] Not run: two passes in a row under 3% (stopping rule).
C1. [x] Close-out after the pass reviews (results identical): pinned
        `exp2_neg` bit patterns and a belief-propagation state hash for
        both rules (each shown by mutation to catch a one-ulp change);
        `LANES` constant with a compile-time bound and `q` built in eight
        lanes; comments (scalar-FPU cost of the lanes, SMALL's rule to be
        re-checked with instruction counts, `math.rs` wording,
        `tanh_half`); bench `stage` usage and N = 0; progress corrections;
        ADR frame and crowded-slot time.
Later single-pass ideas, each a new hypothesis needing approval (not
started): an early stop driven by the movement of the soft totals rather
than the unsatisfied-check count; an early stop that allows longer
plateaus once the unsatisfied-check count is already low (the E1
losses converged after plateaus of 15+ rounds).
Later single-pass work (changes results, each measured): early stopping of
failing candidates, then sum-product versus min-sum as the host default;
continuing past a CRC-failing codeword; normalised sync threshold with a
smaller K; multi-pass API additions.

## Phase 3: single-pass improvements that change results — APPROVED (2026-10-27)

Status: **approved by the maintainer on 2026-10-27**, revised as the architects
asked. Order: E0 → E1 → E3; E2 and E4 are measurements only in this
phase. A checkpoint follows every step; E0 is reviewed before E1 starts.

### Goal

Faster single-pass decoding on hosts (and evidence for the small-target
choice) through changes that alter decode results, each its own measured
change behind paired gates. Nothing here adds a pass, subtraction or
a-priori decoding. Speed is headroom for later work, so a lost decode
weighs more than a saved millisecond.

### Ground rules for every step

- **One change per step**, its own commit(s), progress and findings
  entries, and a checkpoint. A step that fails a gate or misses its cost
  threshold is reverted and recorded.
- **Paired results, saved.** Old and new decoders run on the *same*
  seeded slots. Results are saved per slot and per transmitted message,
  keyed by set and seed, so any later commit pairs against a saved
  baseline and the files are the evidence for re-pins.
- **Measurement sets (encoder-made, seeded; in the decode bench, not in
  `cargo test`):**
  - sweep: one signal per slot, random offsets, −22…−15 dB in 0.5 dB
    steps, 1 000 slots per point;
  - crowded: 10, 20 and 40 distinct messages per slot (−16…+6 dB),
    200 slots each, compared **per transmitted message** (each message
    of a slot is one pair; overlapping signals are separate messages,
    and a message counts as decoded when its payload is in the output);
  - edges: early and late signals (±1.6…±2.4 s), band edges, partial
    slots;
  - empty: the bulk inputs (noise, weak and strong carriers, clipped,
    floored, impulsive);
  - a **fresh seed block** of sweep and crowded, used only to confirm a
    chosen value;
  - both configurations (`HOST`, `SMALL`) unless a step names one.
- **Decode gate ("no loss beyond noise")**, per set and never traded
  between sets: with b = pairs decoded by the old decoder only and c =
  pairs decoded by the new only, b − c ≤ 2·√(b + c) over the set, and
  b − c ≤ 3·√(b + c) at every point (every sweep SNR, every crowded size,
  every edges case). The sweep's 50% point may not move by more than
  about 0.05 dB (bootstrap confidence interval reported).
- **False-decode gate:** zero on the empty set and in the bulk run;
  everywhere else the new decoder never has more false decodes than the
  old at any point. Every false decode, old or new, gets a findings
  entry. E0 records the baseline counts.
- **Choosing a value (k, K):** the value chosen on the main seeds is
  confirmed on the fresh seed block; if it does not pass there, the
  next more conservative value is taken (and confirmed the same way).
- **Cost:** times are the median of at least five runs (interleaved A/B,
  loop-aligned builds), alongside deterministic counts — rounds per
  candidate, candidates through belief propagation, image sizes, stack
  frames. Thresholds are minimums, each measured against the previous
  accepted step; host figures are provisional until measured on the
  target class. No other cost (time per stage, memory, flash, stack)
  may worsen by more than 3%.
- **External acceptance per step**, outside this repository.
- **CLI compatibility:** output format version 0 unchanged (same keys,
  same meaning); `--config host|small`, `--raw` and `--profile` keep
  their behaviour; the profile line may only gain keys. No new CLI flag:
  new settings are reached through `DecodeConfig` and the bench.

### Pinning

- The existing golden decode hashes and counts stay, as pins of the
  decoder with the new features **off** (stall off, 200 candidates).
  Tests run that setup explicitly.
- Each step that changes a preset adds pins for the **new defaults**
  (hashes, counts, floors) in the same commit, each commented with the
  step and date.
- Findings record, per golden slot and setup, the messages gained or
  lost and, for each lost message, whether it is truly lost or still
  decoded through another candidate; and any field that moved
  (frequency, dt, SNR, rounds).
- Floors for a new default are set from its measured counts; a floor
  below the "off" floor needs the paired evidence quoted in the commit
  message.
- The belief-propagation state hash pins both stall off (as now) and
  stall on, with the round at which it stopped.
- A pin changed without a findings entry is a defect.

### API decisions

- `DecodeConfig` gains `stall_rounds: u8` (0 = off) and
  `const fn with_stall_rounds`, validated (at most `max_rounds`).
- The unsatisfied-check count is computed only when stall is on, so the
  "off" path costs nothing extra.
- E3 changes a preset's `candidates` value, not the `CANDIDATES`
  constant (which stays the buffer size recommendation).
- A preset change updates the `HOST`/`SMALL` docs and ADR 0024 in the
  same step.
- `SMALL` may get its own k, marked provisional until instruction counts
  on the small target exist; it is enabled only if it passes its own
  gates.
- `bp::decode_soft` (profile-exposed, unstable) may change signature.
- `CandidateScratch::last_rounds()` (and `BpScratch::rounds()`) are a
  deliberate public addition (E0): a read-only count of the rounds the
  last candidate ran, whatever its result, for callers that measure or
  budget decoding cost; it costs nothing on the decode path.

### Steps

E0. [x] **Paired measurement tooling and baseline** (results identical).
        Bench modes that run two configurations on the same seeded slots
        of each set, save per-slot and per-message results keyed by set
        and seed, and print the paired tables (b, c, the sign-test
        verdict per point and per set), false decodes, the 50% point with
        its bootstrap interval, and the deterministic cost counts; a
        crowded-slot generator with ground truth; the fresh seed block.
        Baseline for `HOST` and `SMALL` saved and summarised in findings
        (50% point, crowded rates per size, edges, false decodes with an
        entry each, rounds per candidate, time).
    ◆ Checkpoint E0 (results identical; reviewed before E1).
E0a. [x] E0 corrections after its checkpoint (decoder results identical):
         `compare` fails on a (set, block) present on one side only
         (MISSING) or when nothing was compared; a missing 50% point
         fails the shift gate and dropped resamples are reported; exit
         status 1 on FAIL and on usage errors; a per-slot hash of the
         input samples saved and required equal; `decodes_truncated` and
         `candidates_dropped` saved and reported; `cost` spreads its slots
         over the three crowded sizes; `run` records commit, rustc and
         CPU; slot construction reuses the integration tests' helpers
         (the slot bytes change, so the baseline is re-recorded); a typed
         slot record with its own JSON writer; the statistics explained in
         the module docs; percentile sorts once and handles empty input.
         Baseline re-recorded with file hashes, toolchain, CPU, flash,
         `.bss` and stack in findings.
E1. [x] **Early stop of failing candidates.** Rejected (no stall
        setting passes the gates with a 20% saving); reverted in 42e551e.
        - Hypothesis: a candidate that will not converge shows it early —
          its unsatisfied-check count stops improving — so stopping after
          k rounds without improvement saves most belief-propagation time
          at a loss within noise.
        - Change: `stall_rounds` as above; belief propagation tracks the
          best unsatisfied-check count and stops when it has not improved
          for k rounds (within `max_rounds`); the failure is still
          `NotConverged`.
        - Measurement: k ∈ {2, 3, 4, 5, 6, 8, 10, off}, and fixed caps of
          10, 15 and 20 rounds for comparison, for both rules; every
          gate; rounds at which successful decodes converge; chosen k
          confirmed on the fresh seeds.
        - Acceptance: every gate, and belief-propagation time at least 20%
          lower on crowded slots for `HOST` than the E0 baseline. `SMALL`
          gets its own k (provisional) if it passes its own gates.
        - Pinning as above; the state hash adds the stall-on case.
    ◆ Checkpoint E1.
E2. [x] **Host check-node rule — measurement only.** (Measured at
        the E3 defaults: min-sum on `HOST` fails the no-loss gate on both
        blocks, 50% point +0.034–0.038 dB, total −24% per crowded slot;
        no default change. Findings, "Phase 3 E2".) With the accepted
        early stop, sum-product versus min-sum for `HOST`, each with its
        own k, paired on every set, with costs. The default does not
        change in this phase; the numbers go to findings for a later
        decision (assumed, not measured: sum-product is the better input
        for later ordered-statistics decoding). Re-measured after E3. (E1 was
        rejected, so there is no early stop: E2 is measured with stall
        off, at the E3 defaults — `HOST` 100 candidates, `SMALL` 75.)
    ◆ Checkpoint E2.
E3. [x] **Fewer candidates.** (`HOST` 100, `SMALL` 75; paired gates and
        comparison with an external reference decoder passed at those
        values.)
        - Hypothesis: most of the 200 candidates are noise; a smaller
          preset `candidates`, or a threshold on a normalised sync score,
          removes them without losing decodes.
        - Measurement, in order: `candidates` ∈ {200, 150, 120, 100, 75}
          with the accepted early stop; then, only if that alone does not
          pass, a normalised threshold (each candidate's score relative to
          a robust spread of the slot's local-maximum scores, cut-off
          swept). Chosen value confirmed on the fresh seeds.
        - Acceptance: every gate, and total host time at least 10% lower
          than after E1. `SMALL` follows only if it passes its own gates.
        - Pinning as above. After E3, E2's measurement is repeated.
    ◆ Checkpoint E3.
E4. [x] **Continuing past a CRC-failing codeword — measurement only.**
        (Measured: about 1.5 CRC failures per 10 000 candidates; after a
        CRC failure belief propagation never reached another codeword in
        1 964 continued candidates; not recommended. Findings, "Phase 3
        E4".)
        Results identical: count CRC failures per candidate and per slot
        on every set; for messages not decoded, how often a candidate on
        them failed by CRC; and, by running further rounds in the bench
        only, how many extra codewords would be reached and how many of
        them would be wrong. Expected false-decode rate stated (a random
        codeword passes the 14-bit CRC about once in 16 384). Any
        implementation is a later, separate decision with a much larger
        empty-set run.
    ◆ Checkpoint E4; ◆◆ results to the maintainer.

## Phase 4: subtraction and further passes — APPROVED (2026-10-27, revised)

Status: **S0, S2 (with its fix round) and S3 done; S1 not needed; at
Checkpoint S3** (2026-10-28). (Before S2: S0 done, results identical, and revised after
review; S1–S3 then awaited the maintainer's approval, given 2026-10-28.) No subtraction code is in the decoder.
The ADR amendment draft is in ADR 0024 ("Amendment (draft): subtraction
and further passes"). Revision: the bench was split and its reports
fixed (findings, "Bench split, and no-candidate misses told apart"), a
wider crowded set was added and measured (findings, "Wider crowded set,
measured"), the API was simplified, the step order changed (S2 before
any sub-sample start) and the five open decisions were made.

### Goal

More decodes in crowded slots by subtracting each decoded signal from
the slot's audio and decoding the residual again. Pass 1 stays exactly
as it is today; further passes only add decodes. `HOST` gets a pass count
above one only after paired acceptance; `SMALL` stays at one pass (the
residual does not fit a 256 KiB part).

### What S0 measured (findings, "Subtraction ceiling", "Bench split", "Wider crowded set")

The oracle passes remove what earlier passes decoded with the true
waveforms (the slot rebuilt without them, same noise) and decode again
with the same configuration. They are a **same-configuration oracle
reference**, not a bound: a real further pass decodes a different input
(residue, but also a different candidate list), and could in principle
decode more.

- **Crowded set** (10, 20, 40 messages, −16…+6 dB): every message decodes
  alone in its slot (same noise), so the ceiling (decoded by the single
  pass, alone or an oracle pass) is 100% for both presets and blocks;
  every signal is at least 3 dB above the single-pass 50% point. One
  oracle pass takes the host from 69.1% to 91.0% (main) and 91.6%
  (fresh); a second to 96.5% and 97.0%. `SMALL` is within 0.2 points.
- **Wider crowded set** (10, 20, 30, 40 messages, −22…+5 dB, its own
  seeds): here the ceiling binds — the host decodes 62.5% (main) and
  62.3% (fresh) in one pass, 81.8% and 82.0% with one oracle pass, 86.2%
  and 86.4% with two; 89.3% and 89.8% are decoded alone or by some pass.
  `SMALL` is within 0.3 points.
- **Misses by cause** (host, crowded main): of pass 1's 4 328 misses,
  3 486 have a non-converging candidate on them, 354 have no sync peak
  on them, 486 have a peak that the candidate limit dropped, and 2 a
  CRC failure. One oracle pass recovers 77% of the not-converged misses,
  60% of those with no peak and 38% of those dropped by the limit. On
  the wider set (host main) the same causes are 5 299 / 729 / 1 467 / 2.

### Ground rules for every step

As Phase 3 (one change per step, its own commits, findings and
progress entries and a checkpoint; paired results saved per slot and
per message; the measurement sets including the fresh seed block; the
no-loss and false-decode gates; chosen values confirmed on the fresh
seeds; cost as medians of at least five interleaved runs of loop-aligned
builds, plus deterministic counts), with these additions:

- **Pass 1 is untouched.** With one pass, every output, pin and hash is
  bit-identical to today's; each step proves it (release binary,
  golden hashes, `paired_bench compare` against the single-pass runs
  with b = c = 0).
- **Oracle reference.** Every paired result on the crowded and the
  wider set is also reported as the share of the same-configuration
  oracle's gain it recovers (real gain over the oracle's +1 or +2 gain,
  for one or two further passes) and against the ceiling. A share above
  100% is possible (a real pass decodes different input) and is
  reported as measured, not capped. The oracle is re-run with `ceiling`
  at whatever per-pass configuration S3 adopts (its later-pass candidate
  count), so the share always compares like with like.
- **No CLI flag** (superseded 2026-10-28: a flag was requested,
  `--config host,passes=N`; output keys unchanged, profile keys added).
  The pass count is reached through `DecodeConfig` and
  the bench; output format version 0 keeps its keys; the pass number of
  a decode and every per-pass count appear only in profile and bench
  output.

### API (to settle at approval)

- **Pass 1 unchanged**: `start_slot`, `skip`, `feed`, `find_candidates`,
  `decode_candidate`, `DecodeList::push`/`merge` keep their signatures
  and behaviour.
- **The residual** is the caller's: always the **full slot from slot
  sample 0**, with the skipped region (the first `skip` samples) zero;
  the caller feeds `&audio[skip..]`. A buffer shorter than a slot is a
  slot cut short, as with `feed`.
- **Each later pass** uses the existing calls: `start_slot()`,
  `skip(skip)`, `feed(&residual[skip..])`, then `find_candidates` and
  `decode_candidate` as in pass 1, into the same `DecodeList`. There is
  no `start_pass`.
- **`decode::subtract(audio: &mut [f32], decode: &Decode, band: Band)`**
  (a free function, plus any setting S2 shows it needs) subtracts one
  decoded signal from the residual in place. It reads only `audio`, the
  decode and its arguments (no spectrogram), uses bounded stack storage
  only (no new workspace buffer) and is deterministic. It becomes a
  `Decoder` method only if S2 shows it needs decoder state.
- **`DecodeList::next_pass()`** only resets the candidate-index order
  check, so the new pass can push from index 0. The caller records the
  list's length before each pass to know where the pass's entries begin
  (bench and profile use only). Duplicate removal already compares
  against every entry, so a payload decoded in an earlier pass is a
  duplicate, never output twice.
- **Fixed subtraction order**: after pass p, the decodes of pass p are
  subtracted in list order, on one thread. So the split/threaded API
  stays bit-identical to one thread: candidates may be decoded in
  parallel, subtraction is sequential.
- **`DecodeConfig::passes: u8`**, validated 1..=3 (1 = today;
  `with_passes`), and one candidate count for every later pass
  (`with_later_candidates`, default to be chosen in S3; the candidate
  buffer needs the larger of the two counts). Presets keep one pass
  until S3's acceptance.
- **`Decoder::decode_passes(&mut self, audio: &mut [f32], skip: usize,
  scratch, list)`** runs the whole loop itself, pass 1 included: for
  every pass `start_slot`, `skip`, `feed(&audio[skip..])`,
  `find_candidates`, the decodes, and (before a further pass) the
  subtraction of that pass's decodes. It **overwrites the caller's
  buffer with the residual**: on return `audio` holds the slot minus
  every decode of every pass but the last. A pass that adds no new
  decode ends the loop early (deterministic). With one pass it is
  `start_slot`, `skip`, `feed`, `decode` and leaves `audio` unchanged.
- **`report()` after several passes.** `Decoder::report(&list)` keeps
  its meaning — the last search and the last input fed, with the list's
  counters — so after several passes it describes the last pass, not
  the slot. The multi-pass report is defined as pass 1's report (input
  counters, candidate counts, rejection and duplicate counts, all from
  pass 1, as before) with `decoded` and `decodes_truncated` taken over
  the whole list (the output); `decode_passes` returns exactly that. A
  caller driving the passes by hand takes `report()` after pass 1 and
  the list's length at the end. Per-pass candidate, decoded, rejection
  and cross-pass duplicate counts go to profile and bench output only.
- **Output format**: unchanged keys. `cat-ft8-decode` holds the residual
  (it already reads the WAV into memory) and uses the configuration's
  pass count; `--profile` gains per-pass keys (`pass<N>_*_seconds`,
  per-pass counts), as profile keys may only be added.

### Decisions (made 2026-10-27)

1. **Amplitude**: the reference is built at unit amplitude and scaled
   outside `Synth` by S2's estimated complex amplitude. `Synth` gets no
   amplitude parameter.
2. **Fading and drift**: a fading/drift set is added to the bench in S2
   (amplitude fading at stated rates, slow frequency drift, starts
   between samples). It is measured in S2 only; in S3 it is judged on
   false decodes and duplicates, not on no-loss.
3. **Cost**: one total budget per slot, not one per pass. A single pass
   keeps ADR 0024's mean of ≤ 100 ms per crowded slot. Multi-pass: the
   worst 40-signal slot ≤ 250 ms in total, the mean recorded. The
   statistic is the maximum, over every 40-signal slot of the crowded
   set's main block (all 200, not a subset), of that slot's median
   across at least five interleaved runs, one thread. Alongside it, the
   deterministic bound per pass: candidates × 30 rounds of belief
   propagation, plus one `feed` of the slot, one sync search and the
   subtraction of the previous pass's decodes.
4. **A wider crowded set**: added and measured (`wide`: −22…+5 dB, 10,
   20, 30 and 40 messages per slot, its own seeds; existing sets
   unchanged). It is measured only, with no gate of its own, and its
   measurement is a **precondition of S3's acceptance**.
5. **Passes**: validated 1..=3, with the deterministic early stop when
   a pass adds nothing. One candidate count applies to every later
   pass; it is swept and confirmed on the fresh seeds.

### Steps

Order: S2 first, with integer-sample starts; S1 only if S2 shows it is
needed; then S3.

S0. [x] **Clean-up and the subtraction ceiling** (results identical).
        E4's continuation code deleted (1870e8b reproduces it); misses by
        cause and CRC-based false-decode estimates in `run`/`compare`;
        `paired_bench ceiling` (alone decodes and oracle passes) on the
        crowded set, both presets, both blocks. After review: the bench
        split into modules, no-candidate misses told apart (no sync peak,
        peak dropped by the candidate limit), the ceiling column includes
        the oracle passes, and the wider crowded set measured. Findings:
        "Misses by cause", "Subtraction ceiling", "Bench split, and
        no-candidate misses told apart", "Wider crowded set, measured".
    ◆ Checkpoint S0: this plan to the maintainer for approval.
S2. [x] **Subtracting one signal** (integer-sample starts).
        - Change: `decode::subtract` as above: from the decode's tones,
          frequency and time offset, a fine time estimate (rounded to a
          whole sample) and a fine frequency estimate on the residual,
          then a smoothed complex amplitude (the residual times the
          conjugate unit reference from `fill_phase`, averaged per
          segment and interpolated), then the subtraction of the scaled
          reference. Segment length, smoothing and estimator chosen by
          measurement. The fading/drift set is added to the bench.
        - Measurement: **residual suppression in dB** (residual energy
          over signal energy in the signal's band and time span) per
          condition — SNR (−20…+20 dB), dt (−2…+2.5 s, including
          sub-sample offsets the integer start cannot follow), frequency
          (band edges, fractional bins), fade rate and drift — reported
          as median and spread per condition, beside the true-waveform
          subtraction of S0; the timing part of the residue (the same
          estimate with the true start) reported separately. Then, in
          the bench only (no `DecodeConfig::passes` yet), one and two
          further passes on the crowded, wider and fading sets with the
          existing calls: decodes gained, false decodes, and **duplicates
          suppressed per pass** — the main signal of subtraction quality,
          since a later pass that re-decodes a subtracted payload means
          the subtraction failed. Cost per subtraction.
        - **No pass/fail bar on suppression.** S2 only reports: what
          matters is the paired gain in S3, and a suppression threshold
          set before measuring would be arbitrary. The one decision S2
          makes from its numbers is S1's: if the timing residue is
          above −30 dB in any condition, S1 is done; otherwise it is
          not. Hard requirement: no change to any pass-1 output.
        - Done (2026-10-28; findings, "Subtracting one signal (S2)"):
          `decode::subtract(audio, &decode, skip, &SubtractConfig)` with
          `SubtractConfig { segment, drift }` (default one symbol, drift
          on) and a `Subtraction` report with its own `left_db`
          estimate. The plan's `band` argument was not needed; `skip` was
          (the skipped region is neither read nor written). Fine time
          from adjacent symbols' phases per tone step, frequency and
          drift from the same, a least-squares amplitude per segment,
          linear between segment centres. The `fading` set and the
          `suppression`, `passes` and `subcost` modes added to the bench;
          `subtract_wav` example. Single signals: noise-limited residue
          (−27.7 dB at 0 dB SNR, −37.8 at +10), the same at every start
          offset, frequency and drift up to 0.2 Hz/s; fades up to 0.5 Hz
          followed. Further passes (bench loop, host main): share of the
          oracle's gain +1 / +2 crowded 96.6% / 94.8%, wide 93.0% /
          89.5%, fading 94.9% / 91.6%; duplicates 1 of ~10 000
          subtractions after one pass, 0–0.4% after two; no false
          decodes. Cost 3.3 ms per subtraction (one thread). Pass 1
          identical (records, golden pins, decode output of the release
          binary; its bytes moved, see findings).
    ◆ Checkpoint S2 (2026-10-28). **S1: not needed** — the sub-sample
      start's share of the residue is −57.7 dB at a half-sample start
      and −53.3 dB at worst in any trial, far below −30 dB. Open for S3:
      the segment length (1 920 vs 3 840: +2.4 / +3.4 points of oracle
      share on crowded for 4–36 duplicates) to sweep with the later-pass
      candidate count; the subtraction's cost against the 250 ms budget.
S1. [—] **Reference waveform: only what S2 needs** (conditional; not
        needed — S2 measured the timing residue far below −30 dB).
        - Rationale: half a sample of start error (τ = 1/24 000 s) is a
          phase error between tones of 2π·Δf·τ once the complex
          amplitude has absorbed the common part — at most 2π × 43.75 Hz
          × τ ≈ 0.011 rad across the eight tones, about −39 dB of
          residue, of the same order through each tone change. That is
          likely below what amplitude estimation in noise leaves, so
          integer starts are expected to suffice; S2 measures it.
        - Change, only if S2 measures timing residue above −30 dB:
          `Synth` gains a sub-sample start (a fraction of a sample in
          [0, 1)), additively. No amplitude parameter (decision 1).
        - Determinism: with a zero fraction every existing output is
          bit-identical (the waveform golden hashes and the `ft8sim`
          black-box vectors unchanged); non-zero fractions get new pins,
          checked on every CI target.
        - Tests: a fractional start equals the integer-start waveform
          resampled (within a stated tolerance), continuity across block
          sizes, phase at the start, `no_std` and the MSRV build.
    ◆ Checkpoint S1 (if done); S2's suppression re-measured with it.
S3. [x] **Further passes, with paired acceptance.**
        - Change: `DecodeConfig::passes` and the later-pass candidate
          count, `DecodeList::next_pass`, `decode_passes`, the CLI's use
          of the pass count, golden pins for multi-pass setups; `cost`
          gains the per-slot statistic of decision 3.
        - Measurement: passes ∈ {2, 3} on every set, both blocks (edges
          too), plus the wider and fading sets, against the single-pass
          runs; the later-pass candidate count swept, the chosen value
          confirmed on the fresh seeds; `ceiling` re-run at the adopted
          configuration for the oracle share.
        - HOST's default changes only after acceptance; SMALL stays at
          one pass.
        - Done (2026-10-28; findings, "Further passes (S3)"): the API as
          above plus `find_later_candidates`, `decode_passes_staged`
          with `PassReport`; the decode command's `passes=N`; the bench's
          `run`/`compare` per-pass records and gates, `slotcost`, `passes`
          on `decode_passes`. Sweep: segment 1 920–3 840 × later 20–200;
          chosen three passes, 50 later candidates, 3 840-sample segments
          (fresh seeds agree), adopted in `HOST`. Acceptance: every gate
          passes (crowded +3 767 / +3 853 with no loss, zero false decodes
          per pass on every set, expected false decodes within passes ×
          single, sweep interval unmoved); oracle share +1 / +2 98.9% /
          98.2% crowded main, 96.9% / 94.8% wide main; worst 40-signal
          slot 213.7 ms, mean 197.5 ms. Pass 1 identical.
    ◆ Checkpoint S3 (2026-10-28); ◆◆ results to the maintainer.

### Acceptance bars (in this repository)

- **Target:** on the crowded set, paired gains − losses ≥ 2·√(gains +
  losses) on each block. The headline is the share of the
  same-configuration oracle's +1 and +2 gain recovered, on the crowded
  and on the wider set (reported, may exceed 100%), with the ceiling
  beside it.
- **False decodes:** zero on crowded, sweep and edges (both blocks), per
  pass, and on the fading set; still none on the empty set and in the
  bulk run (which alone cannot test later passes: with nothing decoded
  in pass 1 there is nothing to subtract and the early stop ends the
  loop). The expected false decodes from the CRC (CRC failures × 2⁻¹⁴
  per slot) at most passes × the single-pass rate, reported per pass. A
  duplicate in the output is a defect.
- **Other sets:** no loss beyond noise (the Phase 3 gate, per set and
  per point). Sweep: the 50% point's shift and its whole bootstrap 95%
  interval within ±0.05 dB (`compare`'s sweep gate is extended to the
  interval in S3).
- **Wider set:** measured and reported (gain, losses, share of the
  oracle's gain, false decodes, duplicates); no gate of its own, but S3
  is not accepted without it.
- **Cost:** decision 3 — single pass mean ≤ 100 ms per crowded slot
  (unchanged); multi-pass worst 40-signal slot ≤ 250 ms in total (the
  per-slot median statistic), mean recorded; per-pass stage costs (feed,
  sync, belief propagation, subtraction) and the deterministic bound
  recorded.
- **Memory:** the core's working memory and the caller's residual
  reported separately; flash growth on thumbv8m reported from the link
  check (a host image that calls `subtract`).
- **Determinism:** new multi-pass golden pins (hashes and counts); bit
  for bit identical on every CI target (Linux, Windows, aarch64); the
  split/threaded path equals one thread; the single-pass pins unchanged.

### Memory

- The residual is the caller's: 180 000 `f32` samples, 720 000 B on a
  host, beside the core's 234 680 B. The core gains no buffer;
  `subtract` uses a bounded stack frame (reported).
- **Multi-pass gives up block-by-block streaming.** Pass 1 can still be
  fed as the audio arrives, but every later pass needs the whole slot at
  once, so multi-pass decoding is a host feature. A 256 KiB part cannot
  hold the slot (an `i16` residual is still 360 000 B), so `SMALL` stays
  single-pass; the API is in the `no_std` core, and an image that never
  calls it links none of it.

### Risks

- **Fading and drift.** The crowded sets have constant amplitude, exact
  frequencies and integer-sample starts; real signals fade, drift and
  start between samples. Amplitude tracking (the smoothing length)
  trades noise against following a fade; a poor track leaves residue
  that can mask weaker signals or, at worst, decode as something. The
  fading/drift set (decision 2) measures it.
- **Speed ratio to small targets** is unmeasured: the per-pass cost is
  known only on this host. Nothing in this plan targets a
  microcontroller.
- **The oracle is a reference, not a promise.** It removes true
  waveforms; S2's estimates will leave residue, so S3's gain is expected
  below the oracle's, though a share above 100% is possible.
- **Order effects.** Overlapping signals bias each other's amplitude
  estimates; the fixed order keeps results deterministic, not optimal.

### Ideas for a later optimisation step (not in S1–S3)

- Recompute only the spectrogram bins a subtraction touched (the signal's
  band plus the window's spread, over its rows) instead of re-feeding the
  whole slot; this changes rounding, so it would be measured as a
  results-changing step.
- Subtracting during pass 1 as each decode arrives (not possible with
  the fixed-order rule as written).

## S3 fix round (2026-10-28, after the S3 checkpoint)

Results stay identical: every change is result-neutral, or opt-in with a
default that keeps today's output. Proof: pass-1 and multi-pass pins
(only report-semantics changes allowed, each explained); `paired_bench
run host` records equal to S3's on every set with timings removed (the
slot-level counts checked against the per-pass sums); the decode
command's output on the 800 WAV slots equal to cea0bc2's but for the
added `pass` field and the changed profile keys.

1. `Synth`: the phase increment through `i32`, not `i64` (a library call
   on Cortex-M); own commit; `__aeabi_f2lz` call sites back to d4fd2d3's;
   `subcost` of the cast alone.
2. One meaning for the multi-pass report: a new `PassesReport` whose
   `DecodeReport` holds whole-slot totals (search, list and rejection
   counts summed over passes; input counters from pass 1's feed), with
   `passes_run` and why the passes ended; per-pass detail stays in
   `PassReport`. Bench and `--profile` show the totals.
3. `"pass": N` on every decode line of `cat-ft8-decode` (format stays 0).
4. `candidate_capacity()` = max(candidates, later_candidates); no clamp in
   the search.
5. `DecodeList` counters as one `Copy` struct; the per-pass difference
   one method.
6. Count only successful subtractions (`debug_assert`), failures in
   `PassReport::subtract_failed`.
7. Decode command profile: fixed arrays, names only when printing.
8. `Decoder::decode_further_passes[_staged]`: passes 2.. after a pass 1
   run with `decode` (for example fed block by block with `feed_i16`);
   `decode_passes` = pass 1 + this. Test: `i16` blocks then further
   passes on `f32 = i16 / 32 768` equals `decode_passes` bit for bit.
9. Budget: the event callback returns `ControlFlow<()>`, checked between
   passes and between subtractions; `DecodeConfig::max_subtractions`
   (default none) stops before a pass whose subtractions would exceed
   it. The report says which.
10. Stop after a pass that leaves the list full; `max_decodes()`.
11. `Subtraction` non-exhaustive; `Stage`/`PassStep` documented as a
    profiling surface that grows.
12. `MAX_SEGMENTS` with `div_ceil`.
13. Tests: threaded path with nonzero skip comparing every report field;
    audio longer than a slot and skip past its end; nonzero earlier
    duplicates; the forward fill of a segment with no usable samples.
14. Full paired acceptance re-recorded at a clean commit.
15. Open-source wording in the planning files, NOTICE, crate docs, ADR.
16. `slotcost` again: worst 40-signal slot ≤ 250 ms.

Done 2026-10-28 (00c7cbe, 0d3c912, 3ed1aa0; findings, "S3 fix round").
`check.sh` keeps allowing `__aeabi_f2lz`: `subtract` and
`Placement::slot` need the `i64` range.

## O1 fix round (2026-10-29)

Results stay bit-identical to 36cc440 (pins, multi-pass pins, `run`
records with timings removed, the decode command on the 800 WAV slots);
the O1 speed is kept and re-measured.

1. Caller-provided subtraction scratch: `SubtractScratch` (`const fn
   new`) for `subtract` / `subtract_fixed`, `PassesScratch` (candidate +
   subtraction) for `decode_passes*` / `decode_further_passes*`; not
   folded into `CandidateScratch`; not cleared per call.
   `SUBTRACT_STACK_BYTES` back to 4 536 B. CLI, bench, examples, tests,
   embedded check, ADR.
2. Docs: memory and stack on `decode_passes`, `decode_further_passes`,
   `DecodeConfig::passes` and `with_passes`; ADR 0024 link-check figures.
3. Subtraction anchors in the repository: hashes recorded with 36cc440
   (segments 4 080, 7 680, the whole waveform and 3 840; skip 30 000;
   cut 90 000; drift on and off); the held/rerun test adds 4 080. Subcost
   at segments beyond two symbols, base against final.
4. FFT: the finite, bounded input precondition stated; the reference
   test adds subnormals, signed zeros and full-scale coherent input.
5. `Synth::increment`: `debug_assert!` below 2³¹, the margin tested.
6. AArch64 at run time: the release test suite and a `run` identity
   block on a Raspberry Pi 5, records compared with x86-64.
7. The record identity pass from the committed final tree.
8. `slotcost` and `subcost` on both hosts, base and final in one session.

Done 2026-10-29 (59bb2c7, 2dd54dc, c3f080f; findings, "O1 fix round").
Item 3's subcost found the second reference run (segments beyond two
symbols) about 12% slower than at 36cc440; c3f080f fixes it.

## O2: second decode-time round (2026-10-29)

Same ground rules as O1: results bit-identical to the O1 fix round (pins,
multi-pass pins, the 24 subtraction anchors, `run` records with timings
removed, the decode command on the 800 WAV slots), the same `f32`
operations in the same order, no new soft-float helpers on Cortex-M; up
to five steps, each timed on x86-64 and the Cortex-A76 against the one
before and kept only if it wins on one without losing on the other.

1. Profile first (`perf` on x86-64; stage timers and `subcost` on the
   A76) and pick targets from it.
2. Steps kept: the reference generator in runs per symbol part
   (08d5d8e); `exp2_neg`'s floor without a conversion on x86-64
   (fbc5857); sync scored a start row at a time (27bb0d5); the
   generator's increments without a conversion on x86-64 (d6bab4f).
   Rejected: the envelope-multiply skip with an `f32` offset counter
   (slower on both hosts); step 2's floor on AArch64 (no gain).
3. O1 follow-ups (b39ce66): per-image static RAM
   ceilings in `check.sh` (small and encoder-only 256 KiB, host 512
   KiB); `peak_bytes` documented as leaving out the subtraction scratch
   (key unchanged); `PassesScratch` steered to a `static`; the
   `Removal::refs` wording; the 7.4 KB and 14 KB frame figures told
   apart.
4. Identity at every step's clean commit; the release test suite and a
   `run` identity block on the A76 at the final commit; the release
   decode command's output on the 800 WAV slots.

Done 2026-10-29 (findings, "Decode time, optimisation round (O2)").

### O2 fix round (2026-10-29)

Results bit-identical to b465b75 on every target, as in O2.

1. One generator: `fill`, `mix` and `skip` through `fill_phase` /
   `skip_with` over a 64-sample stack chunk; the per-sample `run` and its
   stale timing comment deleted; `increment` and `increment_lanes` one
   helper with one cfg site. Encoder output proved equal (tests against
   the per-sample reference; 1 000 cases of `synthesize`, `fill`, `mix`
   and `skip` hashed against 0186703); encoder timed before and after;
   flash, frames and static RAM per image on thumbv8m and thumbv7em.
2. Docs and tidying: `costas_score`'s doc back in place; `present`
   counted in `costas_scores`' main loop; `floor_small` domain doc and
   `debug_assert!`; check.sh's RAM ceilings in one table.
3. Tests: "every tone triple" made true with de Bruijn B(8,3) windows;
   `increment` against the original `as i64` truncation; the exhaustive
   `_everywhere` tests in CI's release job on x86-64.
4. Identity and timing at the final code commit (69c5bd6): tests,
   clippy on four targets, `run` records, the 800-WAV output, x86
   `slotcost` against 0186703, the A76 test suite.

Done 2026-10-29 (findings, "O2 fix round").

### Open items

- **Cortex-M run time of `fill_phase` and `find_candidates`** (an O2
  follow-up before calling the round done for microcontrollers).
  Not attempted: no Cortex-M board was available.
  Steps 1 and 3 of O2 and the chunked encoder change the code shape
  there; only flash and frames are measured.

### Open API question (settled in O3)

`PassesScratch` held the candidate scratch and the subtraction scratch
together. Since 81db219 the decoder's subtractions use the spectrogram's
idle buffer, `decode_passes*` take the `CandidateScratch` alone, and
`subtract` takes any byte buffer: there is no combined type.

### Proposal for an acceptance round: `i16` residual

Measured in O3 (findings): the multi-pass residual held as 16-bit samples
halves the caller's 720 000 B; no measurable decode change on the run
sets or the 800 WAV slots. Changes results and the residual's type, so
it needs its own plan and acceptance round.
A proposed gate for it is in findings.md, "Proposed: `i16` residual,
acceptance round" (O10; proposed, not yet run).

## O3: CPU and memory per decoded signal (2026-10-29)

Same ground rules as O1 and O2: every committed step bit-identical to
cc68e22 on every target (tests and pins, the 24 subtraction anchors, the
exhaustive tests, `run` records with timings removed, the decode
command's 800-WAV output). Targets now include memory as well as time:
peak working memory, static RAM per image, stack. Up to five steps, each
its own commit with before/after numbers on x86-64 and the Cortex-A76;
rejected attempts recorded with numbers.

1. Profile first: `slotcost`/`subcost` stage times on both hosts, `perf`
   on x86-64; memory from `check.sh --stack`, `.bss`/`.data` and the
   profile keys.
2. Candidate steps (from the profile): belief propagation over the 522
   edges rather than 83 × 8 padded lanes; the time search's rotations
   hoisted out of the groups; the subtraction's sine and cosine from one
   table read per value; the multi-pass subtraction's held reference in
   buffers idle between passes (no `SubtractScratch` in the decoder).
3. Changes that would alter results (a narrower residual, fewer
   spectrogram rebuilds, frequency-domain subtraction) are prototyped
   only (not committed) and written up as proposals for a separate acceptance
   round.

Done 2026-10-29 (findings, "CPU and memory per decoded signal (O3)"):
93fa40d (rotations once per trial) and 81db219 (the subtraction's
reference in the spectrogram's idle buffer; `subtract` takes any byte
buffer; `PassesScratch` and `SubtractScratch` removed). Rejected with
numbers: belief propagation over the 522 edges (x86-64 −14% BP, A76
+2.3%), a shared cosine/sine decode (slower on both), two other forms of
the hold's write loop. Proposal for an acceptance round: an `i16` residual
(720 000 → 360 000 B per stream; no measurable decode change in the
prototype).

## O3 fix round (2026-10-29)

From the O3 follow-ups; every step bit-identical to cc68e22 on every target
(the only visible change: no candidates after a stopped decode).

1. A stopped decode leaves the decoder as after `start_slot`; the level
   buffer taken once per pass's subtractions.
2. Tests: narrow band with an exact and a padded level buffer; the
   scratch-size test over the skip/cut/dt matrix.
3. RAM ceiling less a stated stack budget; `SUBTRACT_STACK_BYTES` with
   the rotations; docs (importable names, narrow-band threshold, check
   order).
4. One timing (`held` sliced once), kept only if no worse on the A76 and
   clearly better on x86-64.
5. Out of tree: a hotspot profile of a three-pass slot on the A76, and
   the share of passes 2–3 BP runs repeating a failure on identical LLRs.

Done 2026-10-29 (findings, "O3 fix round"): 37aa031, 13f88ed, b37df17;
the slice rejected (no gain on the A76). Profile: subtraction 57% of the
A76 slot (fit loop 25%, removal 13%, time search 13%), belief
propagation 25%, feed 14%. BP repeats on identical LLRs: 1.4% of rounds,
not worth a skip. Next CPU targets: the fit and removal loops and the
reference's cosine/sine (12% of the slot).

## O4: CPU per decoded signal, fourth round (2026-10-30)

Bit-identical to 91ee9fe; the ranked O3 targets, in order: a joint
cosine/sine, an `input()` fast path, the belief-propagation edge layout
(only in a materially different form from O3's), small items (the
envelope multiply in the time search's middles, an exact float counter
in the removal), and an O3 follow-up (one helper lending the level
buffer). A76 decision rule as in the O3 fix round; re-profile at the end.

Done 2026-10-30 (findings, "CPU per decoded signal, fourth round"):
872bd59 (middles skip the envelope), 657543e (BP edges grouped by
degree: BP −3% A76, −17% x86-64; frame −568 B), 66ba24b (helper).
Slot A76 203.4 → 201.2 ms (−1.1%), x86-64 114.3 → 110.3 (−3.5%).
Rejected: joint cosine/sine (+14.6% `subcost` on the A76), `input()`
fast path (+0.4%), float counter (+5.8%). Remaining bit-identical gains
judged ≤ 2% each.

## O5: CPU per decoded signal, fifth round (2026-10-30)

The last bit-identical round (identical to 46fdf4d) before the measured,
result-changing rounds; from the open items at the end of round O4, listed
below. A76 decision rule as before.

1. The decoder's subtractions without the report's sums (a
   crate-internal entry; the public `subtract` and its anchors
   unchanged); check whether the fit's `xx`/`n` are dead.
2. Belief-propagation messages kept in the degree-grouped edge layout,
   the round in place (no copy, clearing or scatter; one cursor).
3. Tests: a structural edge-map test and a bit-for-bit comparison with
   the round's first form over random states.
4. The time search's symbol cores named and asserted against the
   ramps; the waveform-length and generator-start assumptions stated.
5. Docs (ADR 0024 flash figures, the O4 notes' wording).
6. Cortex-M33 evidence for 657543e (static instruction counts).
7. Out of tree, for the acceptance rounds: cost and decodes per pass,
   distance of later-pass decodes from the previous pass's, and how
   often the time search repeats.

Done 2026-10-30 (findings, "CPU per decoded signal, fifth round"):
f0bb4ab (subtractions without the report: A76 slot −7.0%, x86-64
−5.8%; a `const` generic form was +4% on x86-64 and rejected; the
fit's `xx`/`n` were thought removed by the compiler: true only where
the fit closure is inlined, corrected in O6), 02ff55e (messages
in the edge layout: time unchanged, static RAM −236 B, round frame
2 176 → 88 B), 92970ba (tests), 1b47a55 (symbol cores), a5a2034 (docs).
Slot A76 201.2 → 187.5 ms (−6.8%), x86-64 110.3 → 104.2 (−5.5%).
M33: 657543e removes 21% of the transcendental evaluations and about
15% of the round's instructions (static). Measurements: pass 3 is 26%
of the A76's multi-pass time for 4.7% of the decodes (corrected in O6); 99.8% of pass-2 and
99.7% of pass-3 decodes lie within 50 Hz of a decode of the pass
before (a region of 45% / 16% of the band); the time search repeats in
0.14% of subtractions.

## O6: CPU per decoded signal, sixth round (2026-10-30)

From the open items at the end of round O5 (1. the fit's sums and
correction in locals; 2. a sine table padded by its end point; 3. doc
fixes; 4. out of tree, for the acceptance rounds: a frequency gate on the
later passes and a pass-3 trigger); bit-identical to 3f16549. Done (findings, "sixth
round"): 1d028a1 (fit sums in locals: time unchanged on A76/x86-64,
kept for the Cortex-M33), padded sine table rejected (A76 +2.7%
subtraction), 73ebf5d (docs). Acceptance-round measurements: the later-pass
cap is the lever (50 → 20: −10.4% A76 for 3 lost of 42 433); the
frequency gate saves nothing as specified; pass-3 trigger k = 2 adds
−4.6 ms for 27 lost.

## O7: release profile and the later-pass cap (2026-10-30)

From the open items at the end of round O6 (the release build profile;
a doc and a comment fix; a pin for the report's projection; out of
tree, the later-pass cap); bit-identical to c472100. Done (findings,
"seventh round"): release profiles measured (none wins by 2% on the A76;
defaults kept), 5704d32 (doc and comment), a437134 (projection pin),
notes corrected. Out of tree for the acceptance round: later-pass decodes'
ranks by load, the S3 sweep reconciled with O6 (d), fixed caps and the
proportional rule on three blocks. Recommended: later-pass cap 25.

## O8: later-pass cap 50 → 25, acceptance round (2026-10-30)

The first result-changing round since S3. One code commit:
`HOST.later_candidates` 50 → 25, its doc (the measured cost: the loss
sits in 40-signal `fading`/`wide` slots, at the edge of the validated
40; callers raise it with `with_later_candidates`) and the pins that
move with it. `SMALL` runs one pass and must stay byte-identical.

1. Gate criteria written in findings.md before the acceptance run
   (below and findings, "eighth round").
2. Acceptance on the `fresh` block (crowded, wide, fading; never used
   for the cap measurements, which used `main`, `cap1` and `cap2`), the
   paired gates on every set of both blocks, the 800 WAV slots, the
   ceiling run and the A76 timing. If any criterion fails: no commit;
   report and re-measure, do not retune.
3. Text: O7 notes' corrections; the planning files' wording for
   material not in this repository; a boundary test for `Fit::det` if
   it changes no result.
4. After the cap: a fresh A76 profile of the three-pass slot (to choose
   between the `i16` residual and vector sine/cosine rounds), local CI
   and the Raspberry Pi 5 release suite.

Gate criteria (fixed in advance; every one must pass):
- Sets: `crowded`, `wide`, `fading` on the `fresh` block (used once for
  the verdict), the existing paired gates (`compare` against the cap-50
  and single-pass records), the 800 WAV slots.
- False decodes: 0, absolute, everywhere.
- Pass 1 byte-identical (`host,passes=1` and `small` records and WAV
  output; pass 1 of every `host` record); only passes 2 and 3 may differ.
- Lost: each a pass-2/3 decode ranked beyond 25 at cap 50, each logged;
  at most 8 on the `fresh` block (above 8: stop, re-measure, no retune).
- Gains and every 800-WAV difference listed and explained.
- Ceiling run (oracle passes) and the `wide` set's low-SNR messages
  (below −16 dB): loss rate at most the per-set rate on `main`/`cap1`/
  `cap2` (crowded 0, wide 1 of 50 996, fading 9 of 35 888).
- Speed: A76 three-pass slot at least 7% faster than ce09c5d, same
  hygiene (one source path, a target directory per commit, hashes
  checked, alternated rounds, throttle flags before and after).

Outcome (findings, "eighth round"): **not adopted**. Every criterion
passes but one: of the 3 messages lost on `fresh` (bound 8), one ranked
4 in pass 3 at cap 50: it sat 29 Hz from a pass-2 decode of rank 35
that the cap pushes into pass 3, so it was never searched without that
signal. A76 −8.70% per slot, no false decode, no gain, pass 1
unchanged. The candidate stays on a local branch (0f0341c); `HOST`
keeps 50. Whether a knock-on loss of this kind is acceptable is a
decision for the next round's criteria, not a retune of this one.
Text items and the `Fit::det` boundary test done (a4fe8e6, 1c1c8a8).

## O8b: re-gate of the later-pass cap on a new block (2026-10-30)

0f0341c unchanged, tested once on the unused block `accept2` (crowded,
wide, fading; ceiling mode) against ce09c5d, under a criterion that
names the knock-on loss (findings, "re-gate on a new block"; fixed
before any run). Pass: 0f0341c joins the branch with the doc naming
knock-on losses, then identity, local CI and the Raspberry Pi 5 suite.
Fail: the cap is dropped; no third block.

Outcome (findings, "re-gate on a new block"): **fail; the cap is
dropped.** Lost 5 on `accept2` (pooled 8), every loss explained (4 of
kind (a), 1 knock-on), no false decode or gain, pass 1 identical; but
the ceiling run's `fading` loss rate is 5 of 12 168, above O7's 9 of
35 888. 0f0341c stays unmerged; `HOST` keeps 50.

## O9: vector sine and cosine in the subtraction (2026-10-30, acceptance round)

A result-changing CPU round, developed on the local branch `o9-vsin`
(not `feat/cat-ft8`) and put to an acceptance round later. The A76 profile at O6 puts 53.7%
of a three-pass slot in the subtraction, the fit loop and the time
search bound by two table-interpolated sine lookups per sample, which
the vector units cannot gather (the padded-table attempt of O6 lost to
general-to-vector register moves in half-vectorised loops).

1. The decoder's per-sample sine and cosine in the subtraction (the
   fit's reference, the removal's second run, the time search's
   correlations) from a minimax polynomial on the `u32` phase: integer
   reduction to the nearest quarter turn, both polynomials on the
   remainder, swap and signs by bit operations, so that a loop over
   samples vectorises with nothing scalar inside it. The degree chosen
   by measured accuracy against the table (largest error over every
   `u32` phase; the residual left by clean signals) and by A76 time.
2. Lane-split, fixed-order sums: the fit's five sums and the time
   search's two in four lanes keyed by the sample index (sample j in
   lane j % 4, each lane in sample order, the lanes added as
   `(l0 + l1) + (l2 + l3)`), so the order is the same on every target
   and does not depend on the scratch size or block splits. Loops are
   split so that the sine/cosine is a plain map (a loop the compiler
   vectorises) and the sums a separate pass.
3. Portable Rust only: no `unsafe`, no `std::arch`, `f32`, MSRV 1.75,
   `no_std`; no fused multiply-add (Rust never contracts). The encoder
   (`sin_turns`/`cos_turns`, `Synth`) keeps its table and stays
   byte-identical; only the decoder's subtraction changes. The time
   search's 15 rotations per trial keep the table (not per sample).
4. Steps measured one at a time on the A76 and x86-64 (same hygiene as
   O5–O8: one source path, a target directory per commit, hashes
   checked, rounds alternated, throttle flags before and after; under
   about 2% on the A76 is noise), with static Cortex-M33 instruction
   counts per sample (thumbv8m host image) and `check.sh --stack`.
5. Out of tree: the effect on `main`, `cap1`, `cap2` (never `fresh`,
   `accept2` or any other block): decodes lost and gained against
   bafed37 per set, false decodes, pass 1 unchanged, and the 800 WAV
   slots; the pins re-pinned with each change explained.
6. A proposed gate written in findings.md, naming an unused block for
   acceptance; **the acceptance run is not made** until the criteria
   are settled.

Status (findings, "ninth round"): developed and measured on `o9-vsin`
(a5c4a6c, a1119ed, ee7c0ce, d4e669e; ADR note 0c6f3bf). Degree 5/4.
A76 three-pass slot 187.0 → 151.1 ms (−19.2%), x86-64 −19.0%; on
main/cap1/cap2 1 lost (marginal), 0 gained, 0 false, pass 1 identical.
Gate fixed on block `accept3` (candidates 44d01ba, fallback ee7c0ce);
44d01ba passed and is merged (findings, "Acceptance run on `accept3`").

## O10: the spectrogram's transform, and small fixes (2026-10-30)

A bit-identical round on the local branch `o10-fft` from ddfd48d: every
output equal to ddfd48d's (records, CLI output, encoder), no more
memory, and the Cortex-M33 static cost of the transform not worse (it
runs in the small one-pass image too).

**A. The spectrogram's FFT** (`fft::power_bins`, 17.7% of the A76
three-pass slot at 55bbbff, in every configuration).

1. Measure first: an out-of-tree microbenchmark of one row (load and
   window, each of the six stages, the real split and powers, the
   per-bin `log2`) on x86-64 and the A76, and the AArch64 and x86-64
   code of the stages; cycles per transform.
2. Change no butterfly's arithmetic or operation order: independent
   butterflies side by side (adjacent `k` within a block), so a vector
   unit takes them together; the work buffer as separate real and
   imaginary arrays (same 15 360 bytes); twiddles laid out or read so
   lanes need no gather where possible; the real split and powers as
   plain loops that vectorise; fewer bounds checks. Identity by
   construction (each lane is one butterfly's own operations) and by
   tests: the transform against the reference bit for bit at every lane
   count, the powers against the form as first written bit for bit, the
   existing pins, the records and the 800 WAV slots.
3. Cortex-M33: flash, stack (`check.sh --stack`) and instructions per
   transform (the image run from `_start` in an instruction-set
   emulator, instructions counted inside `finish_row` and its callees)
   not worse than ddfd48d's. Where the target has no vector unit the lane
   count is one (the same results by construction).
4. Under about 2% of the A76 slot is noise: keep the simpler form.

**B. Small fixes from the O9 follow-ups** (all output-identical):
`Correction::skip` without the n < 2³² bound (halve the even factor,
then `wrapping_mul`); the ceiling mode's elapsed seconds to stderr (its
stdout then compares byte for byte; this removes that figure from
stdout, nothing else); `math.rs` comment and test notes (re-pin note,
the S5 coefficient's provenance, wrapping); findings corrections (BP the
largest single stage; 1f7d398's message reads the mutation backwards;
long lines).

**C. Plan only:** a proposed `i16` residual acceptance round (findings,
"Proposed: `i16` residual, acceptance round"), not run.

Status (findings, "tenth round"): 4089b5b (FFT), e641a61, 5cb0e43,
7f89879. A76 three-pass slot 151.1 → 142.0 ms (−6.0%), one pass −9.3%,
x86-64 −4.0%; every record, WAV output and encoder output identical;
Cortex-M33 instructions per spectrogram row −12.4%, flash −132 B, stack
unchanged. The `i16` gate is proposed, not yet run.

Checks: local CI (fmt, clippy on the workspace, all features and the
thumbv8m library, tests with the ignored ones, MSRV 1.75, docs,
`check.sh --stack`, thumbv7em, no FMA and no `f64` helper in any
thumbv8m image); `paired_bench run` records of `main`, `cap1`, `cap2`
equal to ddfd48d's on x86-64 and the A76; the 800 WAV slots
byte-identical (but the moved ceiling figure, which the CLI does not
print); the encoder identical; A76 `slotcost` and a per-stage profile,
rounds alternated, one source path, a target directory per commit,
binary hashes compared.

**O10b, review follow-ups** (same branch, output-identical):

- `bin_powers` reduced to one form, if the M33 instruction count does
  not rise.
- The stage size `l` as a const generic.
- The lane checks derived from `STAGES` and evaluated per lane count,
  so `fft::<8>` fails to build (MSRV 1.75).
- The lengthened O9 lines reflowed, in their own commit.
- The bin-960 wording corrected.
- The small image's decode output compared in the emulator.
- The wording notes.
- A76 timing re-run with the live throttle bits sampled once a second.

Status (findings, "Review follow-ups"): 78d4f2f, 47739f1, 4af3304.
- M33 instructions per row −0.6% (1 027 705), flash +344 B.
- Every record (x86-64 and A76), WAV output and encoder output is
  identical to ddfd48d's.
- The emulated small image's decodes, spectrogram and decode list are
  byte-identical to ddfd48d's on seven slots.
- A76 three-pass slot 151.1 → 142.8 ms (−5.6%; 7f89879 142.0, the
  difference mostly BP placement). No live throttle bit in any sample.

## O12: belief propagation, bit-identical (2026-10-30)

A bit-identical round on the local branch `o12-bp` from 593b7c1: every
output equal to 593b7c1's (records, CLI output, encoder), no more
memory, and the Cortex-M33 cost of belief propagation not worse (it is
about 65% of the one-pass slot, the configuration of the small image).
Belief propagation (`sum_product_round` and `decode_soft` around it) is
32.7% of the A76 three-pass slot.

1. **Measure first.** On the A76 (user-space hardware counters, which
   the Raspberry Pi 5 allows without privileges) and x86-64 (`perf`): cycles,
   instructions, L1D misses and branch misses per edge of one round,
   in an out-of-tree microbenchmark over realistic states; the
   annotated AArch64 and x86-64 code of the hot loops (A76: a sampled
   PC histogram); the Cortex-M33 instructions per round and per
   one-pass slot of the small image in the instruction-set emulator,
   and the round's stack frame. Record cycles per edge and a floor:
   per edge, the loads, stores, floating-point operations by class and
   divides in the AArch64 code, each divided by the A76's throughput
   for that class (two FP/vector pipes, one divider, two load and one
   store per cycle); the floor is the largest of those quotients.
2. **Stop rule (fixed now, before any number).** Stop and record that
   belief propagation is at its floor, changing no code, if either
   - the measured round is within 1.3× of the floor of step 1, or
   - no candidate reaches 2% of the A76 three-pass slot or 3% of the
     M33 one-pass slot's instructions.
3. **Candidates** keep every floating-point operation and its order,
   so identity holds by construction: layout and indexing, bounds
   checks, hoisting, the loop shape of the check and variable passes,
   the per-round copies and the stopping test's bookkeeping, and the
   tanh/atanh path only where exactly the same operations remain.
   Identity also by tests (the round and the decode bit for bit against
   the current form over random states and edge values, saturation
   included), mutants that those tests catch, then the records and the
   800 WAV slots.
4. **Decision rule.** Under about 2% of the A76 three-pass slot is
   noise, unless the M33 one-pass slot gains 3% or more; otherwise the
   simpler form is kept. An M33 regression in belief propagation is not
   accepted.

Checks: local CI (fmt, clippy on the workspace, all features and the
thumbv8m library, tests with the ignored ones, MSRV 1.75, docs,
`check.sh --stack`, thumbv7em, no FMA and no `f64` helper in any
thumbv8m image); `paired_bench run` records of `main`, `cap1`, `cap2`
(`host`, `host,passes=1`, `small`) equal to 593b7c1's on x86-64 and
the A76; the 800 WAV slots × configurations × modes byte-identical; the
encoder identical; the small image's decode output in the emulator
byte-identical on the seven slots of O10b; A76 `slotcost` three and one
pass, rounds alternated, one source path, a target directory per
commit, binary hashes compared, the live throttle bits sampled once a
second (any live bit voids the run). No acceptance block is used.

Status (findings, "Belief propagation, twelfth round"): a04fc5a,
6fd70e8 (`tanh_half` computed once; the select kept where nothing
vectorises), 3120384 (24 values at a time in the tanh and atanh
passes), 7a5898d (min-sum in place), d1a9334 (totals swapped by
reference), 26bb83a (stopping test per check), d2667f1 (one exit),
636350d (the min-sum check's size as a type on the hosts). Stop rule
not met: the A76 round was 2.4× its floor (now 1.7×). A76 three-pass
slot 142.75 → 126.25 ms (−11.6%), one pass 29.6 → 21.7 (−26.7%), BP
−41.7%; the small configuration 16.1 → 15.5 ms; x86-64 three passes
−5.0%, one pass −11.4%; Cortex-M33 one-pass slot −9.6% (small image, min-sum) and −2.8%
(host image); flash −124 / −172 B, decoder frame −8 B. Every record,
WAV output and encoder output identical.

## O12b: belief propagation review follow-ups (2026-10-31)

On `o12-bp` after 1b1cc91; every output equal to 593b7c1's.

1. **Tests the review found missing**, each with the mutant it must kill:
   - a decode-level differential test of `decode_soft` against its
     593b7c1 form (both rules; `max_rounds` 0, 1, 2, 3, 7, 30, 255 and,
     per vector, the round it converges at and the one before), so a
     decode that converges exactly at the limit is pinned (mutant: the
     round limit tested before the checks);
   - stopping-test states in which every one of the 83 checks is the
     first to fail (mutant: the last check skipped);
   - the forms used where nothing vectorises (the select in
     `tanh_half`, the slice form of the min-sum check, one value at a
     time in the passes) selectable by a const parameter, so the host
     tests run both forms (mutant: the select's negative branch
     returning `x`); and the host image's sum-product path added to the
     emulated Cortex-M33 output comparison.
2. **Simplifications**: `VECTOR` by `target_arch` (x86-64, AArch64),
   not by `target_feature` (32-bit ARM with NEON keeps these loops
   scalar); the min-sum check over plain slices cut to 6 or 7, if the
   M33 code stays the same and x86-64 within noise.
3. **One candidate, the variable-side sums**: every variable has
   exactly three checks, so a compile-time `VAR_EDGES: [[u16; 3]; N]`
   (each variable's edges in check order) turns the per-check scatter
   into `next[i] = llr[i] + m[a] + m[b] + m[c]`, the same additions in
   the same order, one loop for both rules. Measured on the A76 (three
   passes and one), x86-64 and the M33 emulator (small one-pass slot,
   host image). **Kept if the A76 three-pass slot gains ≥ 2% or the
   M33 small image's one-pass slot ≥ 3%**; flash growth up to +2 KB is
   accepted for it (the maintainer's decision, recorded with the result).
   Otherwise rejected with its numbers, and belief propagation is
   recorded as done for bit-identical work.
4. **Findings corrections**: the d1a9334 + 26bb83a grouping recorded as
   a deviation decided after measuring; 3120384's M33 code "same count
   (small image), +1 instruction a round (host image)"; the work-branch
   commit hash dropped; the lane count's fragility in the toolchain-bump
   checks.

Checks: as in O12 (local CI with MSRV 1.75 and `check.sh --stack`,
thumbv7em, no FMA and no `f64` helper; records of `main`, `cap1`, `cap2`
× `host`, `host,passes=1`, `small` on x86-64 and the A76; the 800 WAV
slots × configurations × modes; the encoder; the emulated small image's
output on the seven slots, and the host image's; the Pi release suite).
Timing: rounds alternated, one source path, a target directory per
commit, binary hashes, the live throttle bits sampled once a second on
another core (any live bit voids a run).

Status (findings, "Belief propagation, review follow-ups"): 76151f8,
676d274, 49db9e3, c6e0e4e, 627d356, ee047b8; the four mutants the review
found surviving are killed. The variable-side sums: A76 three-pass
−1.21% (with flat inputs −1.94%), M33 small one-pass −1.62%, flash
+1 052 / +1 444 B; rejected under the fixed bar. Belief propagation is
done for bit-identical work. Every record, WAV output, encoder output
and emulated M33 output (small and host images) identical.

## O13: the subtraction, measure first (2026-10-31; measurement only)

The subtraction is about 57% of the A76 three-pass slot (72.4 of
126.2 ms, about 2.1 ms per subtraction). No code changes in this step:

1. A fresh sampled profile of the merged head on the A76 (the PC
   sampler out of tree) and, where user space allows, hardware counters
   on each stage: the fit loop, its waveform generator, the time
   search, the removal. Per stage: ms per slot, cycles and instructions
   per sample, IPC, and what bounds it (issue, a pipe, latency, memory),
   with the annotated AArch64 hot loops; the Cortex-M33 static size and
   emulated instructions of each stage in the host image.
2. Placement noise: the subtraction moved by about 0.66% between builds
   that did not change it. Propose how a gate accounts for it.
3. One to three ranked bit-identical candidates and a stop rule,
   written into findings before any of them is implemented.

Status (findings, "The subtraction, measured first"): 72.1 of the
125.8 ms three-pass slot, 32.0 cycles a sample, 2.0× an issue floor; by
stage the time search 18.2 ms, removal 16.9, reference 13.3
(latency-bound), generator 8.7, correction 7.4, fit 6.7. Ranked:
several four-lane chains in the reference and the time-search
products; the removal's ramp index as an exact `f32` per lane; the
fit's sums kept in registers. Stop rule and a placement-noise
tolerance for gates recorded. Not implemented.

## O13: the subtraction, bit-identical round (2026-10-31)

On the local branch `o13-sub` from 67e2458. Every output equal to
67e2458's (records, CLI output, encoder, the emulated Cortex-M33 small
and host images' decodes); memory never larger. These rules are fixed
before any new measurement.

**Candidates, in this order**, one commit each, each judged against the
branch head before it:

1. **Several independent four-lane chains side by side** in the
   reference (cosine and sine) and the time search's products, with the
   count set by `VECTOR` (one chain where nothing vectorises, so the M33
   code stays as it is); and the seven polynomial constants the products
   loop re-makes (`dup`) every iteration hoisted out of it.
2. **The removal's ramp index as an exact `f32` per lane**: `j − from`
   is below 2²⁴, so an `f32` per lane (a 32-bit conversion, or a lane
   counter stepped by 4.0) is exactly `(j − from) as f32`, replacing the
   64-bit conversions and lane inserts. The exactness is proved in the
   code's comment and by test.
3. **The fit's five lane sums kept in registers and the sine loaded
   once.**
4. **The variable-side sums in belief propagation** (and the flat
   edge-variable inputs; the O12b candidate forms), entered again under
   this round's rule.

**Decision rule**, per candidate, with no regrouping after measuring:

- Timing: A76 `slotcost host,passes=1 host 200 5`, the candidate against
  its parent in two alternated rounds, one source path, a target
  directory per commit, binary hashes compared, the live throttle bits
  sampled once a second on another core (any live bit voids the run).
- The changed stages are the slot benchmark's stages that hold the
  changed code (`subtract` for 1–3, `belief_propagation` for 4). Their
  gain G is the parent's summed stage means less the candidate's, ms.
  The bar B is 2% of the parent's three-pass slot mean.
- The tolerance A is the larger of 1.0 ms and the largest move of an
  untouched stage in the same A/B.
- **Keep** if G ≥ B + A, or the Cortex-M33 one-pass slot's emulated
  instructions fall by ≥ 3% (the small image; for 4 also the host
  image; 1–3 do not run in a one-pass slot, so for them only the A76
  bar can carry a candidate). **Reject** if G < B − A and the M33 bar
  is not met.
- **Inconclusive**, re-measured with a second build pair (both commits
  built at a second, different source path): G between B − A and
  B + A, or the untouched stages' net move above 1.0 ms. After the
  second pair the candidate is decided on the mean G of the two pairs
  against B, with no further pairs.
- **Bounds** (a candidate that breaks one is rejected): no Cortex-M33
  instruction regression in either image (the one-pass slots, and for
  1–3 the subtraction's instructions in the multi-pass measurement
  image); small-image flash unchanged, except +2 KB allowed for 4 (as
  recorded in O12b); host-image flash at most +512 B for 1–3 (+2 KB for
  4); no larger stack frames; static RAM unchanged.

**Stop rule**: stop and record the subtraction as done for bit-identical
work if the measured subtraction is within 1.3× of its issue floor
(counters, as in O13's measurement), or no candidate reaches the bar.

**Tests**, one commit with each change: the new form against the
current form bit for bit (random and edge inputs, both `VECTOR` forms
through a const parameter as in 49db9e3), and a mutant per new test
that it kills.

Checks: local CI (fmt; clippy on the workspace, all features and the
thumbv8m library; tests with the ignored ones; MSRV 1.75; docs;
`check.sh --stack`; thumbv7em; no FMA and no `f64` helper in any
thumbv8m image); the 73 800 `paired_bench run` records identical on
x86-64 and the A76; the 800 WAV slots × configurations × modes
byte-identical; the encoder identical; the emulated small and host
images' decodes on the seven WAV slots identical; the Pi release
suite. No acceptance block is used.

Status (findings, "The subtraction, thirteenth round"): all four kept.
- d486205: 16 samples at a time (subtract −5.07 ms).
- d116122: the ramp index in `i32` (−6.45 ms).
- 94ae1b8: the fit's sums out of line (−3.48 ms).
- 57cbc67: belief propagation's sums by variable and inputs by edge (BP
  −3.34 ms).
- e3f5444: test fix.

Candidate 3 passes by 0.20 ms; candidate 4's G is 3.34 ms against its
parent, about 2.5 ms against the same-code median (corrected in O13b;
kept). A76 three-pass slot 125.81
→ 107.28 ms (−14.7%), one pass 21.70 → 20.30, the subtraction 72.07 →
56.59 (−21.5%), 1.81× its floor (from 2.01×). Cortex-M33: the
subtraction −7.3%; the one-pass slots −1.6% (small) and −2.9% (host).
Every record, decode and residual is identical. The one changed output
is `static_table_bytes` in `--profile` (+1 566, the BP tables), and
flash is +1 444 B (small) and +600 B (host) net.

## O13b: review follow-ups (2026-10-31)

On `o13-sub` after 41f7368. Decodes, records, residuals and encoder
output equal to 67e2458's; the one output that may change is
`static_table_bytes` in `--profile` (the tables, below). These rules are
fixed before any new measurement.

1. **Belief propagation's graph stored once.** `check_edges()` takes
   each check's variables from `EDGE_VARS` (they are the same bytes, in
   the same order, as the padded check list's first `DEGREES[c]`), and
   the stopping test walks `check_edges()`: the same checks in the same
   order, so it stops at the same first failing check. The padded check
   list moves to the tests, which keep it as an independent derivation
   from `PARITY_CHECKS`. `TABLE_BYTES`, its doc, the table accounting
   test and ADR 0024's table row follow. A non-regression check, not a
   bar:
   - A76: its belief-propagation stage, in the three-pass and the
     one-pass slot, is compared with the median over this round's
     builds whose belief-propagation functions are byte-identical to
     the parent's (the standing rule below). It is a regression if
     either is above that median by more than A (the larger of 1.0 ms
     and the largest untouched stage's move against the same builds).
   - Cortex-M33 (emulated): the one-pass slot of the small and the host
     image not up by more than 0.1%; flash not larger in either image;
     no larger stack frame; static RAM unchanged.
   - A regression in either is recorded and the change not kept in
     that form.
2. **`scaled_cos_sin` without its type parameter**: the weights are
   always `f32`. The `if W > 1` guards stay (without them the thumbv8m
   library grows). Check: the AArch64 `paired_bench` and both M33
   images' functions identical instruction for instruction (names
   aside); no timing.
3. **Tests**: the removal at and before the centre with base −0.0, a
   positive slope, −0.0 audio and positive references, where the clamp's
   +0.0 is observable (mutant: the clamp returning −0.0).
4. **The removal's index bound as a release `assert!`**, once per run,
   outside the loop. Kept if it costs nothing measurable: the AArch64
   removal loops the same length (28 and 168 instructions), the A76
   subtract stage not above its same-code median by more than A, and
   the M33 subtraction's instructions (the multi-pass image on s0086)
   up by at most 0.1%. Otherwise a comment names the callers that
   guarantee the bound, and the `debug_assert!` stays.
5. **`paired_bench slotcost` prints each pass's new decodes** (list
   entries added) and its cost per new decode (the pass's summed stage
   means ÷ its new decodes per slot). Output of the bench tool only.
6. **Alignment trial for measurement builds.** The four O13 builds whose
   belief-propagation code is byte-identical (a003d6e, d486205,
   d116122, 94ae1b8; BP 23.83–24.64 ms in O13), each built as now and
   with `-C llvm-args=-align-loops=64 -C llvm-args=-align-all-functions=6`
   (64-byte loops and functions), all eight timed in one session (two
   alternated rounds). The measure is the spread (largest less
   smallest) over the four builds of each stage whose functions are
   byte-identical in all four. Adopted for measurement builds only if
   the aligned builds' largest such spread is at most half the plain
   builds' and the plain spread is at least 0.4 ms (otherwise the trial
   cannot show a gain); released builds unchanged either way.
7. **Findings corrections (O13)**: candidate 4's gain against the
   median of the same-code builds; the round described as "decodes,
   records, residuals and encoder identical; one profile metadata field
   changes"; the circular non-regression clause and its replacement;
   the second-pair rule's leniency (it ignores the tolerance); that
   candidate 4 was entered again under a rule changed in advance.

Checks: as in O13 (local CI with MSRV 1.75 and `check.sh --stack`,
thumbv7em, no FMA and no `f64` helper; the 73 800 records on x86-64 and
the A76; the 800 WAV slots × configurations × modes identical except
`static_table_bytes`; the encoder; the emulated small and host images'
decodes and the multi-pass image's residuals; the Pi release suite).
Timing: rounds alternated, one source path, a target directory per
commit, binary hashes, the live throttle bits sampled once a second on
another core (any live bit voids a run).

### Standing rule for timed gates (from O13b)

The changed stage's baseline is the median over every build in the
round whose changed-stage functions are byte-identical (compared
function by function in the disassembly, addresses and names aside),
not the parent's measurement alone. A sequential gate otherwise hands
each candidate its parent's placement: a stage that one commit's
layout slowed becomes a free gain for the next commit that changes it.
The tolerance for untouched stages (the larger of 1.0 ms and the
largest untouched move) stays.

### O13b result

Every check passes and every change is kept (findings: "Review
follow-ups (O13b)"). Against the same-code medians: c520517 subtract
+0.04 ms; 3daa258 BP −0.25 ms (one-pass −0.11); f8f2a7b BP +0.04 ms;
M33 one-pass +0.019% (small) and +0.038% (host); flash −572 B and
−500 B; static RAM and stack unchanged. Cost per new decode by pass:
0.84, 5.20 and 11.09 ms. Alignment trial: spread 0.82 → 0.41 ms,
adopted for measurement builds only (aligned and plain numbers are not
comparable).

## OSD sizing round (done, 2026-10-31; measurement only)

Measurement first; the decoder is unchanged (the default release
binaries byte-identical to the round's parent, checked). The question is
whether ordered-statistics decoding (Fossorier and Lin, 1995) of the
candidates belief propagation fails on would buy decoded signals more
cheaply than the third pass does. It is sized here, not implemented in
the decoder. The measurement code is a `paired_bench` subcommand and, for
the Cortex-M33, an image rewritten out of tree; as in E4 it is removed
afterwards (or kept in the bench only) and the commit to reproduce it is
recorded. Nothing from WSJT-X is read; the OSD and its acceptance test
come from the published literature.

**Sets: already-used blocks only.** `crowded`, `wide`, `fading` on
`main`, `cap1` and `cap2`; `sweep`, `edges` and `empty` on `main`;
`host`, `host,passes=1` and `small`. No unused block is touched: they
are kept for the acceptance round.

**What is measured, per pass, per set and by SNR (the ≤ −17 dB band
separately):**

1. **The pool.** Every candidate whose belief propagation fails (not
   converged, CRC failure, all-zero), split by whether it sits on a
   transmitted message (the existing rule: tone 0 within 4 Hz, start
   within 0.12 s) and whether that message was decoded anyway (by
   another candidate or pass). For each failed candidate on a message,
   against that message's codeword:
   - the Hamming distance of the channel's hard decisions and of belief
     propagation's last totals' hard decisions (174 bits);
   - the errors inside the most reliable basis: positions ordered by
     |soft bit|, Gaussian elimination over GF(2) picking the 91 most
     reliable independent positions, and the true codeword's
     disagreements with the hard decisions there. OSD of order i finds
     the true codeword in its list exactly when this count is at most
     i, so this gives OSD-0/1/2/3's reach directly. Both inputs (channel
     soft bits and belief propagation's last totals) are measured.
2. **What OSD-1 and OSD-2 would recover.** A measurement-grade OSD
   (bit-packed elimination, order-i reprocessing over the basis, the
   best codeword by correlation discrepancy, then the CRC-14 and the
   message's plausibility: it unpacks, and its fields are the kinds the
   decoder lists) on every failed candidate. Counted: recovered (the
   chosen codeword is the transmitted one), new decodes (its message
   not otherwise decoded in the slot, per pass and after all passes),
   duplicates, and wrong codewords, each as a function of a distance
   threshold on the chosen codeword (a trade-off curve, not a chosen
   threshold).
3. **The false-decode rate it would add.** Every CRC-passing,
   plausible codeword that is not a transmitted message is a false
   decode: on `empty` (every acceptance is false) and on the
   off-message candidates of every set. Two acceptance forms are
   measured: the best codeword, then the CRC (2⁻¹⁴ per noise candidate
   before any threshold, about 0.005 false decodes per slot over 75
   failures), and the best CRC-passing codeword of the list (OSD-2's
   list holds 1 + 91 + 4 095 codewords, so about one noise candidate in
   four would pass by chance). The distance threshold is what holds the
   rate down, and with it the expected count in these blocks is near
   zero, so counting alone is weak. The rate is also estimated from its
   factors: the measured share of noise candidates whose best codeword
   is under the threshold, × 2⁻¹⁴ for the CRC, × the measured
   plausibility pass rate of random payloads; the counted false decodes
   are the check, with their 95% upper bound (rule of three) stated.
4. **Cost per candidate.** A76 µs per failed candidate for OSD-1 and
   OSD-2 (elimination and reprocessing separately), timed under the
   standard protocol (alternated rounds, one source path, binary
   hashes, live throttle bits); Cortex-M33 emulated instructions per
   candidate, small and host images; scratch (the 91 × 174 bit matrix
   is about 2 KB, on the caller's scratch, not the stack), the stack
   frame, and flash. The per-slot cost follows from the failures per
   pass (about 75 in pass 1 of a crowded slot).
5. **The decision metric.** Per pass and in total: ms of OSD per slot
   ÷ new decodes it adds per slot, against the third pass's ms per new
   decode as `paired_bench slotcost` now prints it (A76 and M33). The
   report says which order, which passes and which candidates (all
   failures, or only those above a sync or soft-bit score) would beat
   the third pass and by how much, with the false-decode rate at each
   point. It recommends whether to open the acceptance round; it does not
   change a default.

**What the later acceptance round would need** (written before it runs):
- its criteria fixed in advance: the order, the candidates it runs on,
  the distance threshold and plausibility test, the gain bar (new
  decodes per slot on crowded, wide and fading, and in the ≤ −17 dB
  band), the no-loss bar, the CPU bound (ms per new decode below the
  third pass's; the M33 small image's budget in instructions, flash,
  RAM and stack);
- one block never used before for every set it judges, so the
  threshold chosen here is not tested on the data it was chosen from;
- a false-decode bound: at most a stated rate per slot at 95%
  confidence, from a run of empty slots on unused seed blocks large
  enough for that bound (with none observed, three divided by the
  number of slots), plus the factor estimate above;
- the 800 WAV slots against the reference decoder (black box), and
  every output identical with OSD off.

### Fixed before any measurement (branch `osd-size` from 511bf32)

Everything below is fixed in this commit, before any number is taken;
nothing is chosen after seeing data. The decoder is unchanged: the only
library change allowed is a `profile`-only accessor for the candidate's
soft bits and belief propagation's last totals (absent from the default
build, so the default release `cat-ft8-decode` stays byte-identical to
511bf32's; checked by hash). The OSD is written here from Fossorier and
Lin (1995); no other implementation is read or copied.

**Configurations.** `host` (three passes) and `small` (one pass).
`host,passes=1` is host's pass 1 (the same search and candidates), with
its new decodes counted against pass 1's list; it is derived from the
host run, not run again.

**Blocks.** `crowded`, `wide`, `fading` on `main`, `cap1`, `cap2`;
`sweep`, `edges`, `empty` on `main`; and, for false decodes only,
`empty` on `bulk01`…`bulk20` (46 000 slots already used in E4). No
other block, and no new seed block, is touched.

**Pool.** Per pass, every candidate whose `decode_candidate` fails (not
converged, CRC, all-zero). Per pass k of host, the decoder is run with
k passes and the last pass's candidates are decoded again (outside any
timing) for their soft bits; a slot whose decode ended before pass k
has no pass-k pool. On a message: the existing rule (refined tone 0
within 4 Hz, start within 0.12 s); on several, the one whose codeword
is nearest the channel's hard decisions. Decoded anyway: the message's
payload in the list after that pass, and after all passes.

**Inputs.** The channel soft bits (`llr`, positive favours 0) and belief
propagation's last totals. Hard decision 1 where the value is
negative. Reliability |value|.

**Most reliable basis (MRB).** Positions in order of reliability,
largest first, ties to the lower index; Gauss–Jordan elimination over
GF(2) on the generator's 91 rows takes each position in that order as a
pivot if it is independent of the pivots so far, until 91. The MRB
error count e is the number of pivot positions where the true codeword
differs from the hard decisions; OSD of order i lists the true codeword
exactly when e ≤ i (reported for i = 0…3).

**The OSD (orders 1 and 2).** The list: the codeword re-encoded from the
hard decisions on the basis, then every flip of one basis bit, then (order 2)
every pair, in pivot order. The discrepancy D of a codeword is the sum
of |value| over positions where it differs from the hard decisions.
Two acceptance forms:
- **A (best, then CRC):** the codeword of least D (ties: first listed),
  accepted if its 91-bit message part is non-zero, passes the CRC-14 and
  is plausible;
- **B (best CRC-passing):** the least-D codeword among those whose
  message part is non-zero and passes the CRC, accepted if plausible.

Plausible: `unpack` with `NoHashes` returns `Ok` (so Field Day and RTTY
Roundup, which it reports as unsupported, are not). The plausibility
rate of random payloads: 1 000 000 uniformly random 77-bit payloads
from a fixed seed.

**Metrics and the curve.** For the accepted codeword: dH, its Hamming
distance from the hard decisions, and Dn = D / Σ|value| (scale-free).
Acceptance at threshold T: metric ≤ T. Curves over Dn ∈ [0, 0.30] in
steps of 0.0025 and dH ∈ [0, 80]. An accepted codeword is **true** (the
candidate's own message), **other** (another message transmitted in the
slot) or **false** (none; every acceptance on `empty` is false).
Recovered messages are counted once per slot at their first recovery;
**new** means not in the decoder's list (per pass: after that pass;
overall: after every pass of the configuration). Reported per
configuration, pass, set and block, by SNR (the ≤ −17 dB band
separately), and by the candidate's rank in its pass (≤ 10, ≤ 25, all).

**False decodes.** Counted (both forms, every T) on `empty` and on every
off-message failed candidate, with the rule-of-three 95% bound when
none. Estimated from factors, per pass, from the empty slots' failed
candidates (n per slot): form A, n × qA(T) × 2⁻¹⁴ × π, with qA(T) the
share whose least-D codeword is within T (3/N when none); form B,
n × mB(T) × 2⁻¹⁴ × π, with mB(T) the mean number of list codewords
within T per candidate (every list codeword is measured); π the
plausibility rate. The current rate is the decoder's own, measured the
same way on the same empty slots: CRC failures per slot × 2⁻¹⁴ (E4).
**T\*** for each configuration, input, order, form and metric is the
largest grid T whose estimated added rate is at most the current
rate (so the total at most doubles). If the counted false decodes at T*
exceed the estimate's Poisson 95% upper limit, the estimate is rejected
and T* is lowered to the largest T with no counted false decode.

**Cost.** A76: a `paired_bench osdcost` subcommand times, on one thread,
the reliability sort with the elimination, OSD-1's and OSD-2's
reprocessing (forms A and B), per candidate, on every failed candidate
of host's three passes on the 200 40-signal `crowded` `main` slots
(the `slotcost` slots), median of 5 runs; a 64-byte-aligned
measurement build (the adopted rule), two runs in one session, the
throttle bits sampled once a second on another core (any live bit
voids a run), the binary's hash recorded. Its outputs (hashed) must
equal x86-64's. Cortex-M33: an out-of-tree image runs the same OSD
(`no_std`, no heap, `f32`, no FMA) on 16 failed candidates' inputs
taken by a fixed rule (every 50th pass-1 failure of the same slots) and
the emulator counts instructions per call; its results must equal
x86-64's. Scratch bytes, the largest stack frames (`-Z
emit-stack-sizes`) and the OSD's flash (its functions and tables) are
reported. Per slot: failures per pass × cost per candidate.

**The decision metric (fixed).** On the `slotcost` slots, A76: ms of OSD
per slot ÷ new decodes it adds per slot (new after all three passes),
at T*, per pass and for passes 1–2 and 1–3 together, against pass 3's
11.09 ms per new decode (O13b, these slots); also pooled over
`crowded`/`wide`/`fading` × `main`/`cap1`/`cap2` and on the M33 in
instructions. The input, order, form and metric used for the verdict
are those with the most new decodes at T*; the others are reported.
Verdicts:
- **replace pass 3:** OSD on passes 1–2 adds at least pass 3's new
  decodes per slot (3.0) for fewer ms than pass 3's 32.82 ms;
- **supplement:** some pass's OSD costs less per new decode than
  11.09 ms;
- **neither:** otherwise.
For `small`: new decodes per slot per extra A76 ms and per 10⁷ emulated
M33 instructions, beside its mean 0.64 ms per decode. **Promising**
(the later acceptance round's criteria are then drafted, not run): a
supplement or replace verdict. What this cannot measure, and the
verdict does not claim: the knock-on effect of subtracting OSD decodes
on later passes, and any block not used before.

### OSD sizing result

Findings, "OSD sizing". Commits b8ff866 (rules), 5ec0eed, af23f41,
4657bfe, 3f48a52, 48dd456, 2cbb245; the default binaries are
byte-identical to 511bf32's. Two deviations, both recorded there: the
false-decode estimate as fixed counts the all-zero codeword and gives
no usable threshold anywhere, so the estimate counts non-zero codewords
only; and the verdict is also given for each pass's 10 best-scoring
candidates.

- Pool: on crowded slots the missed messages sit a median 34–42 bits
  from the hard decisions; OSD-2 could list the truth for 13–18% of
  them.
- At a threshold matched to the current false-decode rate (9.0 × 10⁻⁷
  per slot, host), with all failed candidates: OSD-1 (channel soft
  bits, best codeword, Hamming distance ≤ 22) 0.070 new decodes per
  slot for 5.4 ms (77 ms each); OSD-2 0.084 for 21.8 ms (260 ms each).
  **Neither replaces nor supplements pass 3** (11.09 ms per new
  decode); replacing it would need 3.0 per slot, at most 0.11 is there.
- On each pass's 10 best candidates: OSD-1, distance ≤ 24, 0.104 new
  decodes per slot for 0.45 ms (4.3 ms each; ≤ 7.2 ms on the `slotcost`
  slots, 0.13 per slot there): **a supplement** (exploratory: the
  subset was chosen after seeing the data, and the rule as fixed gives
  "neither"), at about 0.5% of a crowded slot's decodes. No false decode counted (95% bound 4.2 × 10⁻⁵
  per slot); the estimate is 5.1 × 10⁻⁷ per empty slot.
- Cost: A76 31.0 µs per candidate (OSD-1), 124.9 (OSD-2); M33 0.35 M
  and 2.09 M emulated instructions; flash +6.7 KB (3.6 KB of it the
  core library's sort), scratch 9.2 KB plus 2.2 KB of generator rows.
- Small: top 25, distance ≤ 23, +0.079 decodes per slot for 0.31 ms and
  3.6 M M33 instructions per slot.

## OSD-1 false-decode calibration (fixed before running, 2026-10-31; done)

Part of the preparation for the acceptance round below (the decoder's OSD-1,
e7e7f48; the bench command `osdcal`, same commit).

On branch `osd1`. The sizing round's false-decode rate rests on a
factor estimate (n × q × 2⁻¹⁴ × π) calibrated only at large distances;
in the low-distance tail it under-predicted the counts about threefold
on the 48 300 empty slots already used. This round counts instead.
Empty slots carry no gain information, so the threshold T is chosen
from this calibration alone and nothing here looks at a block with
signals.

**Slots.** The `empty` set (2 300 slots a block: noise, weak and strong
carriers, clipped, floored, impulsive) on blocks `qv0000` … `qv2999`:
3 000 blocks, 6 900 000 slots, named here first and checked absent from
the repository's history and every earlier result file and log.
All 3 000 are run (in segments of 100, `qv0000–qv0099` first); the
count is fixed here, and the run is not stopped or extended on what it
shows. The same slots for both configurations.

**Runs.** `paired_bench osdcal host 10 …` and `osdcal small 25 …` (the
decoder's OSD off; after each pass, the decoder's own OSD-1 on the soft
bits of every failed candidate of rank below 10, or 25 for `small`).
Counted per configuration, by the accepted codeword's Hamming distance
dH from the hard decisions: OSD runs C; least-D codewords that are
non-zero; of those, passing the CRC; of those, plausible (`unpack` with
`NoHashes` returns `Ok`) — every such codeword on an empty slot is a
false decode, F(dH). Also: belief propagation's CRC failures and
decodes per slot on the same slots (the current rate R0 = CRC failures
per slot × 2⁻¹⁴, and its own counted false decodes); for the non-zero
codewords at dH ≤ 30, the message-type histogram and each type's
plausible share (CRC ignored), the 14 syndrome bits and the syndrome's
distribution (dH ≤ 24 and 25–30); and every count by slot kind.

**Decision rule** (per configuration; T ∈ {22, 23, 24}):
- F_T = Σ F(dH) over dH ≤ T (accepted codewords that duplicate a
  belief-propagation decode of the same slot are not new and are left
  out); U_T its exact one-sided 95% Poisson upper bound (2.996 for 0,
  4.744 for 1, 6.296 for 2, …).
- The added rate per slot is bounded by R_T = n × U_T / C, with n the
  larger of C per calibration slot and the candidates OSD runs on in a
  crowded slot (host 14.5 over three passes, `small` 10.1; the sizing's
  pooled crowded/wide/fading figures).
- **T is the largest of 22, 23, 24 with R_T ≤ R0.** If none qualifies,
  the largest T from 16 to 21 with R_T ≤ R0 is reported, and the acceptance
  round uses it; if none from 16 up qualifies, OSD-1 does not go to the
  acceptance round for that configuration.
- Reported beside it, not deciding: the point rate n × F_T / C; the
  factor estimate with π_T from the type histogram (n × q_T × 2⁻¹⁴ ×
  π_T, q_T the share of runs with a non-zero codeword at dH ≤ T, π_T the
  plausible share of those codewords' payloads) against the count; the
  syndrome test (each bit's share of ones, and χ² of the 16 384 values
  against uniform, at dH ≤ 24 and at 25–30); counts by slot kind.

Only aggregate counts are kept (one JSON per segment and configuration,
and one line per accepted codeword), under the local cache; no
per-candidate records.

### Calibration result

Findings, "OSD-1 false-decode calibration (counted)". On 6.9 million
fresh empty slots, as fixed: **T = 21 for host (top 10) and for small
(top 25)**; none of 22–24 qualifies (counted at 22/23/24: host 2/2/3,
small 2/2/6; at 21 and below none). The factor model holds to dH 25
with the measured π_T (0.37–0.39); one recurring EU VHF contest
codeword breaks it at dH 26.

## OSD-1 fix round (2026-10-31; option off, identical)

Follow-ups to c3b7dd7..2980198, as decided by the maintainer; no gate run. Code: `unpack` compiled once behind a generic shim (own commit);
belief propagation's round count in `Work::Osd`'s payload; no `Decode`
origin field, the bench marks OSD-1 decodes from the `Stage::Osd`
callback; `hard_errors` documented; `TABLE_BYTES` by `size_of`, `N <
256` asserted; the check program's OSD images at (10, 21) and (25, 21);
two tests; the public API changes noted in a commit message. Then OSD-1's
cost per run through the decoder (x86-64, M33 emulated; A76 pending),
the findings additions, and the gate below revised (host only). With the
option off, records and the 800 WAV slots must stay identical to
511bf32's. Done: findings, "OSD-1 follow-ups".

## OSD-1 on the best candidates: acceptance round (run once on gosd1: FAIL as written)

Revised from the sizing's draft after the lean implementation (findings,
"Lean OSD-1 in the library"), the counted calibration and the
follow-ups (findings, "OSD-1 follow-ups"). This commit names the blocks
and pins every tool; the round is run once, as written, after it.

**Result (2026-11-01, findings "OSD-1 acceptance round on `gosd1`").** Run
once as written. Every numeric criterion passes (pooled gain 0.0620 per
slot, 0.0210 at or below −17 dB; 0 new false decodes; 0 losses; 0
unexplained; WAV 12 of 12 added decodes in the reference; R 6.29 ms
against 10.74; slot +0.2 ms; OSD 0.20 ms; M33 mean 199 731 and max
226 010; flash and RAM within). `compare --partial` fails two of 25 sets:
crowded (its multi-pass CRC-expectation check, the same in both runs)
and sweep (its two-sided shift check; the 50% point moved 0.052 dB
lower, an improvement). Applied mechanically: **FAIL**. Nothing merges;
no retune, no second block; the reading of those two checks is the
maintainer's decision. (Forward pointer, added later: the maintainer's recorded decision
of 2026-11-01 allows one second acceptance round on a fresh block; see
"OSD-1 on the best candidates: second acceptance round" below.)
The criteria are fixed in the commit that names the block, before any
record of it exists, and applied mechanically: if any fails, nothing
merges; no retune and no second block. (Forward pointer, added later: superseded for one
round by the maintainer's recorded decision; see the second acceptance round
below.)

**Status of the evidence.** The sizing's "supplement" verdict is
**exploratory**: the sizing's rule as fixed (all failed candidates)
gave **"neither"**; the top-10 subset was chosen after seeing the data.
This round is what would make it a result.

**Host only.** `small` is dropped from this round. It has no cost per
signal criterion fixed before seeing data, and the sizing's figures
put it far from paying: about 41 M emulated Cortex-M33 instructions per
new decode (3.6 M per slot for 0.079 new decodes at top 25), and on the
A76 about 7× the small configuration's mean CPU per decode (4.0–4.7 ms
against 0.64 ms). It may come back in a later round with its own
pre-stated cost criterion; nothing here is evidence for or against it.
The small image still links the OSD-1 code (the option is a run-time
setting), so its flash ceiling stays below.

**The change.** `DecodeConfig::osd` (043ee8a, 05fe78f), on a local
branch, as host's setting `OsdConfig::new(10, 21)`: after belief
propagation fails on one of a pass's 10 best-scoring candidates, OSD-1
form A on its channel soft bits; a decode when the least-D codeword's
message part is non-zero, its CRC holds, it unpacks with `NoHashes`,
and it is at most **21** bits from the hard decisions (from the
calibration, not retuned). It enters the list like any decode
(subtracted before the next pass); `Stage::Osd` times it. **Storage:**
OSD-1's 3 576-byte scratch shares the candidate's belief-propagation
storage through a safe two-variant enum in `CandidateScratch` (no
`unsafe`); the generator rows are a `static` table in flash. With the
option off, every decode output identical to the base (shown at
624c4de against 511bf32).

**Origin.** The bench records mark every decode OSD-1 made (`"osd":true`,
624c4de: from the `Stage::Osd` callback, joined on pass and candidate)
and count its runs per slot (`"osd_runs"`);
`compare` splits the new run's gains and false decodes by origin.

**Classifier** (out of tree, a new version beside the old ones, which are
unchanged): **the third classifier version, sha256
`223de7e844830c7628a2b099a9830a8861fa64cb51baaadf4846dd0cf8740d63`**
(from the second, sha256 `cce1e9d0…`, itself from the first,
sha256 `d1e131a0…`); its tests, sha256
`1d633b86f8740e98b98a36c7df3630a9a87a42273a7a9481ba0077eafd8924b0`
(the old cases plus OSD-1's; all pass). v2 widens (s): pass p's search
differing **or** the decodes of some earlier pass differing (payload,
candidate or frequency, in list order) both qualify. Classes, tried in this
order: **(o) OSD decode** — a gain whose new decode is marked, or a pass
move whose earlier decode is a marked new one; (m) marginal and (r)
ranking as before; **(k) knock-on** — a change within 50 Hz of an
earlier-pass changed message that itself resolves (now also to (o) or
(s)); **(s) sequence knock-on** — a change in pass p of a slot whose new
run holds a marked decode in a pass q < p (any frequency) and whose pass
p search differs between the runs (ran in one only, or its
`subtracted`, `candidates_found` or `candidates_kept` differ) or an
earlier pass's decodes differ (v2): the marked
decode's subtraction changed the residual and so the later candidate
list. The distance to the nearest earlier marked decode is printed for
every change after one, and whether it is within 50 Hz is a reported
figure, not a condition. Anything else is unexplained and fails the
round. On the smoke runs (findings, "Pre-gate fixes"; `main`, a used block): 123 gains, 20
moves, no loss; (o) 115, (m) 3, (r) 4, (k) 21, (s) 0, unexplained 0.

**Blocks (named here).** The gain block is **`gosd1`** for `crowded`,
`wide`, `fading`, `sweep` and `edges`; the empty blocks are
**`gosd1e01` … `gosd1e20`** (20 × 2 300 = 46 000 slots). Before this
commit the string `gosd1` was checked absent from the repository's
history (every branch, `git log --all -S`) and from every file of the
local cache and the result tree (a recursive text search: no file holds
it). The pooled gate slots are `gosd1`'s `crowded` (600), `wide` (800)
and `fading` (600): 2 000 slots.

**Run (once; the scripts are pinned by sha256 and live out of tree):**
- x86-64 script (`3fb01f4946b59691f43f8a3386ca82742d8181a8b30c33822cec002c92a40213`):
  `paired_bench run host` and `run host,osd=10:21` on `crowded,wide,fading,sweep,edges gosd1` and on
  `empty gosd1e01…20`; `compare OFF ON --partial`; `gains OFF ON crowded,wide,fading` (pooled bars) and
  `gains OFF ON sweep,edges,empty`; the classifier on OFF and ON; the counting script on ON
  (`db32c83111e99c51e416c4c002472c08fd71524e20e4e68a5f2084241a5c5aa7`: OSD-1 runs per slot, marked
  decodes by pass); the 800 WAV slots with `cat-ft8-decode --config host` (OFF), `--config
  host,osd=10:21` (ON) and the base binary (2980198's) `--config host`; the matcher (below) on OFF, ON and REF. The
  binaries are built from this commit (`git archive`, one source path).
- A76 script (`1a571556776418f6eea7c46f345b78519757f47fa737e39f5e8c7c5487652450`): the aligned
  build of this commit (build-and-copy script `ebdf59f0…`); one run each, alone on core 3, the throttle sampled
  once a second (timing script `fc30de74…`; throttle sampler `b49c7761…`): `slotcost host host,osd=10:21
  200 5 gosd1`, then `osdpath host 10:21 200 21 gosd1`.
- M33 script (`0379884bab447a8b0d2a5c7d3af04a0629d6d9a50cb6f772d9678744a648ea90`): the manifest
  checked, the decoder-path images built from this commit with `cargo +1.93.0`, emulated, summed by the summary script.
- Embedded images: `check.sh --stack` at this commit.

**Criteria, OSD on against OSD off, same commit, same run (host):**
- **G2 False decodes, counted per configuration (host).** **0** false
  decodes in the OSD-on run that the OSD-off run did not list in the
  same slot, **marked or not** (a knock-on false decode fails as an OSD
  one does), in every record, pass and set of the gate block, on its
  empty blocks and in the WAV output. `compare` fails a set on one
  whenever the new run has OSD-1 runs (8332aa5), and `paired_bench
  gains` prints the count. Pooled with the calibration (0 in
  69.0 M host runs at T = 21), the 95% bound stays below the current
  rate (6.3 × 10⁻⁷ against 8.9 × 10⁻⁷ per slot at the mean n = 14.5;
  the factor estimate is reported, not used). One OSD false decode
  anywhere fails the round.
- **Gain** (half the sizing's figure at T = 21, pooled gate slots): at
  least **0.026** new decodes per slot, at or below −17 dB at least
  **0.010**, computed by `paired_bench gains OFF ON crowded,wide,fading`
  (committed in the bench; a message is at or below −17 dB when its
  transmitted `sent.snr <= -17.0`, inclusive), and the per-set gates by
  `paired_bench compare OFF ON --partial` (the gate block is not
  `main`); sweep 50% point not worse than the existing shift gate
  (0.05 dB); `edges` no loss. A new decode is a transmitted message
  decoded with OSD on and not with it off, whatever its origin
  (knock-on gains count; losses are below).
- **G7 Loss:** the existing `compare` no-loss gate (b − c ≤ 3√(b + c)
  per point, ≤ 2√(b + c) per set), and per set the lost messages L at
  most ⌊0.1 × G⌋, G the gained: **explained or not, a loss counts.** So
  in a set with fewer than 10 gains, one loss (an explained knock-on
  loss included) **fails**; with 10–19 gains one loss passes; an
  unexplained message (lost, gained or pass-moved, not classed as an
  OSD decode, a knock-on, or an existing class) fails on its own.
  Every such message is classified by the third classifier version (above).
  **G and L per set are read from the `gains` per-set lines** (`gains
  OFF ON crowded,wide,fading` and `gains OFF ON sweep,edges,empty`), the
  `compare` gates from `compare --partial`.
- **800 WAV slots** against the reference decoder (black box), with
  `cat-ft8-decode FILE --config host,osd=10:21` (the option on) and
  `--config host` (off), plain mode: option off, every decode output
  byte-identical to the base; option on, no slot loses a decode the
  base had, and every added decode is in the reference decoder's
  output. **Reference, pinned:** WSJT-X 3.0.0-rc1's `jt9` (sha256
  `2a70c26b7ecab80ed94f925b9cbb5c206b8687e300b642f9b125eb358dfd85e3`), run once before this commit by
  a reference-run script (`b05b106af4efdbf4941940302352c5d78f7495324f2064e1fd1a9d2b753823f7`) as `jt9 -8 -d 3 -L
  100 -H 3100 WAV` (FT8, the deepest depth, the host band) on the 800 slots (their WAVs' combined sha256
  `3cb4521f…`); its 800 outputs' combined sha256
  `c9cba30ecc7abedd5eaa36f99d26f5f5845a981235e3bec215d50f484eb81856` (11 262 decode lines, 19 of them
  a-priori-flagged). No option-on WAV output existed then. **The matcher** is an out-of-tree script
  (`2e8759fcc79b7eb224df5ad350d87f7d7ceac4e6b6ad51d09d9dd208cff830ef`; its tests
  `2fb85fc9…`, all pass), whose docstring is the rule: reference lines `HHMMSS SNR DT FREQ ~ MESSAGE
  [FLAG]`, DT in seconds relative to the nominal 0.5 s start (our `dt`'s origin), FREQ integer Hz of
  tone 0 (our `freq`); a line whose last token is `a<digits>` (a-priori) or `?` is not a reference
  decode; "within" is ≤ 4.0 Hz and ≤ 0.12 s. **Matching, as fixed in the pre-gate commit:**
  decodes are compared within one slot by message text, after trimming
  and collapsing runs of spaces to one (no other normalisation). An
  "added decode" is a message text in the option-on output and not in
  the option-off output of the same slot; a "lost" one the reverse. An
  added decode matches the reference when the reference's output for
  that slot has a decode whose text is equal token by token, except
  that a hashed-call token (`<...>` or `<CALL>`) in either matches any
  hashed-call token in the other at the same position (the two decoders
  keep different call tables); its frequency must be within 4 Hz and its
  time within 0.12 s of ours (the pinned "on a message" tolerances; the
  reference's printed resolution is within them). A text that matches
  only through hashed-call tokens counts as matched. **The reference is pinned** in the gate
  commit, before any OSD-on output exists: one named reference build
  (its binary's SHA-256 recorded), at its deepest decoding depth with
  a-priori decoding off, run once on the 800 slots and its outputs
  hashed into the commit. **An added decode the reference does not list
  is counted as false (it fails G2)**, whether or not it may be genuine;
  nothing is adjudicated after the run. (Risk accepted: a genuine OSD gain the
  reference misses fails the round.)
- **G1 CPU (A76):** 64-byte-aligned measurement builds, the live
  throttle sampler once a second (any live bit 0–3 voids a run; the
  sticky 0x50000 is the bench's baseline since boot and is recorded,
  not a failure).
  - **Cost per new decode (ratio):** R = [(OSD-1's cost per run through
    the decoder, `osdpath host 10:21 200 21 BLOCK` on the A76 in the
    same session) × (OSD runs per slot on the pooled gate slots, the
    records' `osd_runs`) + (one subtraction's cost, the `subtract` stage
    per subtraction of the same session's `slotcost host` with OSD off)
    × (marked decodes in passes 1 and 2 per slot on the pooled gate
    slots: each is subtracted before the next pass)] ÷ (new decodes per
    slot on the pooled gate slots, as in Gain). **R must be below the
    third pass's cost per new decode.** Both the subtraction's cost and
    pass 3's cost per new decode are **side A (OSD off) of the single
    `slotcost host host,osd=10:21 200 5 gosd1` run** below: the
    subtraction's is A's `subtract` mean of per-slot medians over A's
    pass 2 + pass 3 subtractions per slot; pass 3's is A's printed "ms
    per new decode" for pass 3. The later passes' extra work
    on a changed residual (other than the subtraction) is not in R: it
    is inside the 1.0 ms cap below. Expected count:
    about 104 new decodes on the 2 000 pooled slots (0.052 per slot;
    Poisson SD about 10), so the ratio's own noise is about ±10%.
    Expected R on `main` (the smoke runs, a used block; A76 costs
    of a7a9f6a): 22.8 µs × 14.62 runs = 0.333 ms plus 1.64 ms × 67 / 2 000
    subtracted marked decodes = 0.055 ms, over 0.0615 new decodes per
    slot: about 6.3 ms, against pass 3's 11.06 ms. The 200
    `slotcost` slots carry only about 12 new decodes and are not used
    for the ratio.
  - **Absolute caps**, from one A76 run of `paired_bench slotcost host
    host,osd=10:21 200 5 BLOCK` (the gate block's 200 crowded
    40-message slots, the two configurations interleaved in one binary,
    RUNS = 5, one thread): "up by" is B's `mean` less A's (each the mean
    over the 200 slots of a slot's median total over its 5 runs), at
    most **1.0 ms**; and OSD-1's own time at most **0.5 ms** per slot,
    the `osd` stage's mean of per-slot medians in B (the stage times OSD-1, its
    storage switch and its tests; the next candidate's storage refill is
    booked to belief propagation and is inside the 1.0 ms cap).
    Expected: 22.8 µs × 14.5 runs = 0.33 ms (A76, a7a9f6a, through the
    decoder; the refill too small to measure: −0.5 µs).
- **G4 Cortex-M33 (emulated) instructions per OSD run, through the
  decoder** (the out-of-tree harness pinned by its manifest, sha256
  `f678008d9be2dfb18d19ecabe7a2ab88e11554246e5ee377261c8dcb6c031c45`
  over the image's `Cargo.toml` (`panic = "abort"`, `opt-level = "s"`,
  LTO, one codegen unit), source, linker script and build script, the
  build and emulation scripts and the eight `osdinput` files; built with
  `cargo +1.93.0` (rustc 1.93.0, 254b59607) for thumbv8m.main-none-eabihf at `opt-level = "s"`, LTO;
  emulated with unicorn 2.1.0) (`decode_candidate` with the option on less the same call
  with it off, the next candidate's storage refill included; the
  out-of-tree image fed the host configuration's inputs: the `crowded`
  `main` slots 400 and 401, the input of each of their three passes,
  `paired_bench osdinput host 0|1 1|2|3`, the first 12 candidates of
  each): **mean at most 0.21 M, max at most 0.235 M** (measured at
  05fe78f: mean 199 731, max 226 010 over 15 runs; none accepted, so
  `unpack` did not run; it adds about 2 800 on an accept). Static RAM
  at most **+4 B** against 511bf32 (212 048 and 241 616 B); no frame
  above the current largest (host `subtract_one` 4 808 B; `_start`
  4 104 B), `osd_decode` at most 288 B (measured 272 B); no FMA, no
  `f64` helper; `check.sh --stack` passes (five images).
- **G5 Flash (bytes, the check program's images, option on or off):**
  host image at most **102 400 B**, small image at most **90 700 B**
  (measured at 05fe78f, and unchanged since, the library not having
  changed: 102 256 and 90 564 B; 511bf32 98 128 and 86 468 B). The
  headroom is 144 and 136 B: any library change before the gate is
  re-measured against these.
- G3 (no origin marker) is fixed (above); G6 (small's ≤ −17 dB bar)
  no longer applies.
- **Pinned definitions:** on a message = refined tone 0 within 4 Hz and
  start within 0.12 s; false = CRC-passing, plausible and not
  transmitted; plausible = `unpack` with `NoHashes` returns `Ok`.
- Checks as in O13b (local CI with MSRV 1.75, thumbv7em, records on
  x86-64 and the A76, the encoder, the Pi release suite).

## OSD-1 on the best candidates: second acceptance round (run once on hosd2: PASS)

**Result (2026-11-01, findings "Second OSD-1 acceptance round on `hosd2`").**
Run once as written. Every criterion passes: pooled gain 0.0645 new
decodes per slot (bar 0.026), 0.0190 at or below −17 dB (0.010); 0 new
false decodes (pooled with gosd1: 0); 0 losses; 0 unexplained; `compare
--partial --gain` 25 of 25 sets PASS (sweep 0.075 dB better); WAV 12 of
12 added decodes in the reference; R 6.02 ms against pass 3's 10.59 ms;
slot +0.2 ms; OSD-1 0.19 ms per slot; both A76 runs valid at the 0x0
baseline; M33 mean 199 731 and max 226 010; flash and RAM within.
Applied mechanically: **PASS**.

**Named in this commit (the gate commit), before any record of them
exists.** Gain block **`hosd2`** (`crowded`, `wide`, `fading`, `sweep`,
`edges`); empty blocks **`hosd2e01` … `hosd2e20`**. The string `hosd2`
was checked absent first from the repository's history (every branch,
`git log --all -S`) and from every file of the local cache and the
result tree (a recursive text search and a file-name search: none).
`CODE` = **`689a361696ddb23d16103ca9921cdc0b0132603c`** (the code
commit; this branch's code is unchanged since). The run's settings file, sha256
`0d5c019deb99776f36c5eb1f3384e33fda43e8b15be2e1d74cf296d1d40843f1`;
its manifest `a30d1bd292a5ee21609bc695b50008ecd8c6c9ed058313f5d82aa5aaae0bdef1`;
the binaries' manifest `64712f372faed85b6d89a10ec5cb24f5de9eaf240d48403cf6707919d6e8b4eb`;
binaries (built by the build script from `CODE`): `pb-gate2`
`07ab5217db4ea2b0bad3326d0b5a5ecfe9a29288f97647bb1a8d3689d529ade0`,
`dec-gate2` `5400c744e70356b5b751218aad74298969b6fbb0a1f06a95abe8aad0b8236f30`,
`dec-base` `88281a8450c14317a8563944e670a92d5cd896a658435f9f95d67046f1436b30`.
The scripts and inputs are as pinned below; each is run once after this
commit.

**Why a second round.** The first acceptance round, run once on `gosd1` as
written at 7408489, **failed** (findings, "OSD-1 acceptance round on
`gosd1`"), and that result stands. Every criterion the plan states as a
number passed: pooled gain 0.0620 new decodes per slot (bar 0.026),
0.0210 at or below −17 dB (bar 0.010); 0 new false decodes; 0 losses;
0 unexplained changes; the 12 added WAV decodes all in the reference;
R 6.29 ms per new decode against pass 3's 10.74 ms; slot +0.2 ms;
OSD-1 0.20 ms per slot; M33 mean 199 731 and max 226 010 instructions;
flash 102 256 and 90 564 B. It failed on two of `compare --partial`'s 25
set verdicts, both from checks that do not measure what the round asked:
- **crowded**, the multi-pass CRC-expectation check: the limit (passes ×
  the old run's pass-1 expectation, 3 × 6.10 × 10⁻⁷) is exceeded by the
  OSD-off run on its own (both runs 19 CRC failures, 1.93 × 10⁻⁶ per
  slot); the check fails any three-pass run on this block against
  itself.
- **sweep**, the two-sided shift check: the 50% point moved 0.052 dB
  lower ([−0.070, −0.038]), an improvement, which the symmetric ±0.05 dB
  check rejects; the round's criterion was "not worse".

**A second block: the maintainer's decision (recorded).** The plan at
7408489 said "no retune and no second block". On 2026-11-01 the maintainer,
asked directly whether that line may be superseded for one second acceptance
round on a fresh block, chose **"Allow one retry"**, with the condition
that **if this round fails, the OSD code is deleted**. This draft
supersedes that line for this one round only, on that decision; the
precedent is O8b, the later-pass cap's acceptance round rerun on a new block after its
first block's verdict stood (findings, "Later-pass cap 50 → 25,
re-gate on a new block (O8b, 2026-10-30)"). The `gosd1` FAIL stays
recorded as it is.

**The tool fixes** (findings, "The two compare checks fixed" and
"compare's gates relative to the old run"), on their own merits:
7ccbd48 made the multi-pass CRC check relative to the old run when it is
multi-pass and added `compare --gain` (the shift check one-sided, not
worse by more than 0.05 dB; the two-sided result printed; the default,
for bit-identical rounds, unchanged); 689a361 then made the CRC gate
a paired per-slot sign test (up − down ≤ 2·√(up + down)), made both
remaining absolute false-decode checks relative to the old run (on
`empty`, and in a later pass: a new false decode the old run did not
list in that slot fails; the absolute counts printed), prints both
runs' pass counts when they differ, and added unit tests for the gates.
On the gosd1 records the fixed tool passes OSD off against itself and OSD
on against itself, fails OSD off against OSD on only on the sweep without
`--gain`, and passes it with `--gain`; the saved comparisons of earlier
rounds and every run directory against itself keep their verdicts.

**This round.** Identical to the round at 7408489 in everything —
`OsdConfig::new(10, 21)`, host only, the sets and their sizes, every bar
and ceiling, the reference decoder and its pinned outputs, the WAV
matcher, the classifier v2, `gains`, the M33 harness and manifest, the
A76 commands and the R definition, the scripts' steps — except:
1. `compare OFF ON --partial --gain` with the fixed `compare` (above)
   in place of `compare OFF ON --partial`; new binaries (`pb-gate2`,
   `dec-gate2`), built from the code commit and pinned by sha256 in the
   gate commit; the first round's binaries and outputs are not touched.
2. A new gain block and 20 new empty blocks, never used before, **named
   only in the gate commit** and checked absent from the history and
   every local file first (not `gosd1`, `gosd1e01`–`gosd1e20` or any
   block in the repository's or the cache's records).
3. The gate scripts, new files beside the first round's, pinned by
   sha256 now. Every script sources a shared prelude
   (`037e070d9e1f1eef4974515303f8da065ad8b01a11fb9d26b13a6b84560bab7d`),
   which logs the calling script's sha256 and the manifests' (inputs,
   env, binaries, itself), checks the settings file against its manifest,
   refuses unless its `CODE` is a full 40-character sha naming a commit
   of the repository, checks the inputs manifest
   (`8bb169c2f1b076e10bac3919f9a1f1c130007d3d035024622b82eefc4115d892`:
   the 800 local test WAVs (combined
   hash `3cb4521f…`), the 800 reference outputs, the matcher and its
   tests, the reference runner, the classifier v2 and its tests,
   the counting script, the M33 manifest, the A76 timing, build-and-copy
   and throttle tools, the cross-build and M33 path and summary scripts,
   and the environment script), and refuses
   unless there are exactly 800 WAV files and 800 in the manifest.
   - The build script (`32d914f7a4822577617b889ce52a88003ecec24e506ec2aff871b0cb8b66809e`):
     builds `pb-gate2` and `dec-gate2` from the settings file's `CODE`; refuses
     unless the base binary is round 1's (`dec-base`, sha256
     `88281a8450c14317a8563944e670a92d5cd896a658435f9f95d67046f1436b30`,
     2980198's build); writes the binaries' manifest; refuses to rebuild.
   - The x86-64 script (`c370291dfcb70b9328bbfd0172b5b7a4861470fc034d750266a464951bc53baa`):
     as the first round's except: the checks above and the binaries'
     (their manifest); the blocks from the settings file; `pb-gate2`/`dec-gate2`;
     `compare … --partial --gain`; the WAVs from the cache copy; a new
     output directory (refuses to run twice).
   - The A76 script (`bee314f4363b1a2cb4e51632c6cb09c68455e4a96dbfd0d66e8102bc4b47a0fe`):
     as the first round's except: the checks above; the aligned build of
     `CODE`; the block from the settings file; **before each benchmark it
     refuses to start unless `get_throttled` reads 0x0**; validity by
     the 0x0 throttle sampler (`a275b20ca78263f2f2a6c358ca12f075137dd5bb929651d58bb2693d14ed14e5`;
     a run with no samples is invalid too); a new output directory, or
     with `retry` a second one (below); each refuses to run twice; on a
     void it stops and says so.
   - The M33 script (`dd173b2c534bb8df4db0cbefefb8ba41fc98b52d69f45acbd670a64ad043ee35`):
     as the first round's except: the checks above; the library from `CODE`;
     a new output directory.
   - The counting script copied unchanged (`db32c831…`).

   **Gate commit, in this order:** write the settings file (`CODE` = the full
   sha of the code commit, `BLK` = the gain block, `EMPTY` = the 20
   empty blocks) and its manifest; run the build script (it reads `CODE`);
   then commit the plan naming the blocks and recording `CODE`, the
   sha256 of the settings file, of its manifest and of the binaries' manifest, and the
   three binaries' sha256. The gate scripts are run only after that
   commit.

**A76 validity (new baseline).** The bench's power supply was replaced
on 2026-11-01 (EXT5V 4.997 V; `get_throttled` 0x0 forty minutes after
boot). The baseline is now **0x0**: a run is valid only if **every**
throttle sample during it reads 0x0; **any** bit, the sticky bits 16–19
included, voids it (the 0x0 throttle sampler). The first round's wording ("the
sticky 0x50000 is the bench's baseline since boot … not a failure",
live bits 0–3 void a run) no longer applies; the round-1 A76 numbers
(`gosd1`, and the follow-ups' A76 measurements) were taken on the old
supply and are valid under the old rule, as recorded.

**A voided A76 run** (any throttle bit during it, or no samples) is
**no result — not a fail.** It may be repeated **once**, into a new
directory (the A76 script's `retry` mode), after a reboot of the bench, with the
void recorded in the findings. A reboot is the maintainer's
call: on a void the run stops and is reported, and the maintainer is asked.
**A second void leaves the round incomplete**: reported, **no verdict**.
The A76 script also refuses to start a benchmark while `get_throttled`
reads anything but 0x0.

**Residual risk of the paired CRC gate (disclosed).** Against OSD off,
the CRC gate fails a set when the OSD-on run has at least 5 more CRC
failures than OSD off, slot by slot (up − down > 2·√(up + down) with down
= 0 needs up ≥ 5). OSD-1's own CRC trials are not counted (only belief
propagation's failures are), but a marked decode changes the later
passes' residual, so knock-on candidates can fail the CRC differently.
On `gosd1` up and down were 0 in every set; a knock-on difference of 5 or
more in one set would fail this round even with no false decode.

**What this round can and cannot add.** No library or decoder code
changes between the two rounds, so the criteria that do not depend on
the block **reproduce gosd1's** and are not fresh evidence: the 800 WAV
slots (same corpus, same reference outputs, same code: 12 of 12 added
decodes matched), the M33 counts (same six inputs: mean 199 731, max
226 010), flash, static RAM and stack (102 256 / 90 564 B, +4 B, the
same frames). The **fresh evidence** is everything measured on the new
blocks: the gain and the ≤ −17 dB gain, the false-decode counts, losses
and their classes, the sweep and `edges`, and the A76 cost (R, the slot
and the OSD stage on the new block's slotcost slots). G2's count is
**pooled over `gosd1` and the new blocks** (0 new false decodes on
`gosd1`), with the calibration. The `gosd1` records read with the fixed
tool (passing with `--gain`) are **exploratory**, not a result: the
round's result there is the FAIL recorded above.

No change to T, the candidate count, the bars, the ceilings, the
definitions or anything else. Run once, as written; no retune and no
third block on this subset. **If it fails, the OSD code is deleted**
(the maintainer's condition above).

## O23: the subtraction's reference polynomial, bit-identical (2026-11-03)

Base be3907a. Profile first (A76 microbenchmark and PC samples, x86-64
perf, M33 emulated counts per function and block at opt-level "s" with
`--cfg cat_ft8_minmaxnm`), then one optimisation per commit:

1. The remainder as `(phase << 2) as i32` scaled by 2⁻³⁴ (the same `f32`
   as `r as f32 · 2⁻³²`, exactly), one shift for a mask and a subtraction.
2. The quarter's swap and signs with one sign word (`u`'s top bit) and the
   sine negated, not two sign words; on targets without a vector unit as
   `f32` selects (the Cortex-M33's `vsel`), not integer bit operations.
3. Code-generation bounds for whatever rests on code generation, each shown
   failing on a forced revert.

Constraints: bit-identical everywhere (an exhaustive test against the
first form over every `u32` phase); no memory growth (the "clamp once"
idea is not built); stack and flash changes stated. Evidence as in O22.

## O24: the time search's products and phase generator, bit-identical (2026-11-03)

Base 7f4e73f. Profile first (A76 microbenchmark, counters and PC samples;
x86-64 perf; M33 emulated counts per function and block at opt-level "s"
with `--cfg cat_ft8_minmaxnm`), then one optimisation per commit:

1. The time search's products summed by lane as they are taken, not stored
   and summed after; the half turn's sign on the weight (one sign for both
   parts); the lanes side by side where there is a vector unit, one lane at
   a time elsewhere.
2. Without a vector unit, the generator's overlap runs summed as their
   increments are taken (no stored increments, no second pass).
3. A skipped span's phase sum from its pair of tones the other way round
   (the transition is symmetric about the symbols' boundary), with two
   single increments instead of 960 samples of the generator.
4. Code-generation bounds for what rests on code generation, each shown
   failing on a forced revert.

Constraints: bit-identical on every target; no new scratch or storage
(stack and flash changes stated); the second time-search step's reuse
(303 KB) is not revisited. Evidence as in O23.

## Next: measured, result-changing rounds

Each changes results and needs its own acceptance (the run sets, the
800 WAV slots, a low-level set for anything that narrows the samples):
later passes searched near the previous pass's decodes (b above); a
pass-3 trigger or cap (a above); lane-split fixed-order accumulators in
the fit and removal; the `i16` residual; a phase-rotator reference.

## Sensitivity programme and its first round, N1 (planned 2026-11-09; PASS and merged 2026-11-10)

Named N1–N4 here so as not to be confused with Phase 4's steps S0–S3.
N1 changes results; nothing in it has been run on acceptance data.

Result (2026-11-10): every criterion below passed on the acceptance
data; merged by fast-forward (79ba424). The numbers are in findings.md
("A second soft-bit metric on failure and OSD-1 in two tiers", N1) and
the ADR 0024 amendment of 2026-11-10. The text below is the plan as
fixed.

### Why

Off-air, the decoder finds 72 of the 109 messages the reference decoder
(WSJT-X's `jt9` at depth 3, a black box) finds in one 19-slot recording.
Most misses are signals spread in frequency and fading in time (a
Watterson channel): belief propagation fails on them with 20–45 of 174
hard errors. The corpus's Watterson set (`ft8sim`, fdop 0.2/1/3 Hz,
180 slots) showed the same gap all along (reference 66.1%, this decoder
32.2%), but no acceptance set compared the decoder with the reference on
such a channel: the bench's `fading` set is a slow amplitude fade with
drift, not a spread channel. The maintainer put sensitivity first
(2026-11-09) and set a target of 100 or more of the 109 on that
recording; it is now development data, so the target is judged on new
data (below).

Order (decided 2026-11-09): N1, N2, N3, N4, then the 16-bit residual,
later passes near decodes, the pass-3 cap, and the early belief
propagation stop last.

### What development data showed before the change was fixed

x86-64, development data only (the bench blocks `main`, `cap1`, `cap2`,
the empty blocks `qv0000`–`qv2999`, the corpus's seed-1 sets, the
off-air recording, the 800 WAV slots, and a new 360-slot spread set made
for development: fdop 0.5/1/2 Hz × −18/−16/−14 dB, 40 slots each).
Base 387f343.

- **Tone amplitude in place of log power** as the soft-bit metric wins
  on spread and weak signals and loses heavily in crowded slots with
  strong signals: bench `main` crowded+wide+fading, one pass, 210 gained
  against 511 lost. A regularised log, log2(p + κ·noise) for κ 0.5–2,
  behaves the same way. Log power compresses a strong neighbour's
  leakage; amplitude does not. So the change keeps log power and adds
  amplitude as a second attempt on failure, which loses nothing on the
  same data.
- **OSD-1 on more candidates** (25 or 50 per pass instead of 10) changes
  nothing on the recording or the spread set: the missed signals are
  among the best-ranked candidates.
- **Frequency smoothing** of tone values (±1 bin) and **per-symbol
  weighting** by a smoothed amplitude: 0 to +3 decodes, within noise.
- **A larger OSD-1 distance limit relies on CRC-14 alone.** On the 6.9 M
  calibration slots, accepted codewords at dH ≤ 30 (host, 10 best) are
  268 (about 5.6 × 10⁻⁵ per slot, 63 times the current rate). Of them,
  standard (type 1) messages without a hashed call and without /R or /P
  are 12. The amplitude metric does not change this: its rate of
  non-zero codewords within dH ≤ 30 per run is 2% above log power's on
  230 000 of those slots (the hard decisions, and so the distance of any
  codeword, are the same under any monotone metric).
- **A wider-limit decode changes the residual for the later passes,
  which can go either way.** Subtracted at once, a tier-2 decode (below)
  found in pass 2 left a residue that belief propagation decoded in pass
  3 as a message with one call changed (one WAV slot; 13 hard errors;
  not in the reference's output). Never subtracted, a strong signal that
  tier 2 found in pass 1 stayed in the residual and hid a weaker one the
  base decodes in pass 3 (one WAV slot lost, at T = 31). The rule fixed
  below subtracts a tier-2 decode only once a later decode of the same
  payload that does not rely on tier 2 confirms it; on the WAV slots it
  gives neither the false decode nor the loss. These choices were made
  after seeing the WAV slots, so the WAV criterion below repeats
  development data on this point and is not fresh evidence for it.

### The change (fixed)

1. **Second soft-bit metric on failure.** Unchanged for every
   candidate: refine, soft bits from log power, belief propagation, and
   for host OSD-1 on the 10 best failures at dH ≤ 21. New: when that
   fails and the candidate's rank in its pass is below **R = 10**, the
   soft bits are taken again from tone amplitude and belief propagation
   runs again (same rule, same rounds), then, where OSD-1 is configured,
   OSD-1 on those soft bits with the acceptance of 2.
   - Amplitude: a static 256-entry `f32` table, a(v) = 10^((v − 255)/40)
     for each 8-bit level v (1 024 B), generated at development time and
     checked bit for bit by a test like the level-to-power table; the
     tone value is Σ w_r·w_b·a(level) over the same two rows and two bins
     with the same weights, added in the same order as the power form.
     No square root at run time (ADR 0024, rule 3); only `f32` `×` and
     `+` and table reads, no FMA, no `f64`.
   - Both forms (per tone, and rows looked up once per symbol where
     there is no vector unit) give the same bits, tested as now.
   - The second attempt reuses the candidate's soft-bit buffer and
     belief propagation storage: no new RAM.
   - R = 10 against 20 (an earlier probe): 42 fewer new bench decodes
     over three passes (−6%), none fewer on the recording or the spread
     set, half the extra CPU.
2. **OSD-1 acceptance in two tiers, on the second attempt only** (the
   first attempt's OSD-1 is unchanged, so its output per candidate is
   too):
   - tier 1, dH ≤ 21: as now (non-zero, CRC-14, unpacks with no call
     hashes);
   - tier 2, 22 ≤ dH ≤ **T = 31**: also a type 1 (standard) message
     with no hashed call and no /R or /P suffix, tested on the payload's
     fields (the call fields' hashed range and the two suffix bits), not
     on text.
   - One limit: it does not scale with SNR, rank or pass. Erased
     symbols count in dH as now (an erasure-aware distance belongs to
     N4).
3. **A tier-2 decode is listed but not subtracted** before the next
   pass. If a later candidate decodes the same payload by belief
   propagation or within tier 1, that decode takes the entry's place (its
   frequency, time and counts; the entry keeps its position in the list)
   and is subtracted before the next pass, like a new decode. A tier-2
   decode is never subtracted on its own evidence.
4. `llr_scale` stays 4.0. `SMALL` gets item 1 (belief propagation only;
   it has no OSD-1). New options: `DecodeConfig::retry` (0 = off) and
   the tier-2 limit in `OsdConfig`; the decode command's `,retry=N` and
   `,osd=C:T[:T2]`. With `retry=0` and no tier 2, every output is
   byte-identical to the base's.

**T** was fixed by the rule set before counting: on the development
empty blocks `qv0000`–`qv2999` (6.9 M slots), with the amplitude metric
and OSD-1 on the 10 best failed candidates of each pass, F(T) = accepted
codewords (tier 1 at dH ≤ 21, plus tier 2 by the filter) at dH ≤ T, M =
OSD-1 runs counted; T is the largest of 22–32 with U95(F(T)) × n / M ≤
5 × 10⁻⁶, half the maintainer's budget of 1 × 10⁻⁵ added false decodes
per slot (decided 2026-11-09), where U95 is the exact one-sided Poisson
bound and n the OSD-1 runs per slot (both attempts) of the candidate on
the development `crowded` slots.

Counted (all 30 segments, 6 900 000 slots, 68 999 999 OSD-1 runs, n =
13.81 from the first development run): accepted codewords with the filter at dH ≤ T, and in brackets
without it: 21–26: 0 (0–56); 27: 2 (113); 28: 4 (155); 29: 5 (199);
30: 11 (282); 31: 16 (391); 32: 24 (539). Bounds per slot: 30 →
3.64 × 10⁻⁶, **31 → 4.86 × 10⁻⁶**, 32 → 6.76 × 10⁻⁶; so **T = 31**
(point estimate 3.2 × 10⁻⁶ per slot). The tier-2 filter and the
budget are the maintainer's decisions of 2026-11-09. The bound depends
on n; at the
freeze n is measured again on C's development records and T is
recomputed by the same rule; if it differs, the development run is
redone at the new T before anything else.

### Development results of the fixed change (x86-64)

The development prototype (scratch, not committed) implements the
fixed change at T = 31; its decodes are what C must reproduce at the
freeze. B is 387f343 with the level sets ported.

| Data | B | C | Reference (depth 3) |
|---|---|---|---|
| off-air recording (of the reference's 109), host / one pass / small | 72 / 70 / 67 | 86 / 81 / 73 | 109 |
| development spread set (360), host / small | 178 / 159 | 240 / 194 (gained 62 and 35, lost 0) | 316 (depth 2: 310) |
| corpus Watterson set (180), host / small | 58 / 55 | 86 / 68 | 119 |
| corpus seed 1, host: crowded (2 000), sweep (1 050), dt, freq | 1 738, 487, 210, 150 | 1 759, 505, 210, 150 (no losses) | – |
| corpus seed 1, small: crowded, sweep, Watterson | 1 263, 481, 55 | 1 263, 493, 68 (no losses) | – |

Development spread set by point, host B / C / reference (of 40):
0.5 Hz: −18 dB 6/16/31, −16 dB 22/30/38, −14 dB 38/40/40; 1 Hz: 2/3/26,
22/35/40, 33/40/40; 2 Hz: 1/6/24, 20/32/37, 34/38/40.

Bench, C against B (gained/lost on `main`, `cap1`, `cap2`):

| Configuration | crowded+wide+fading | new decodes at or below −17 dB, per slot | masked | edges | sweep | quiet2+quiet4 | loud | new false decodes |
|---|---|---|---|---|---|---|---|---|
| host | +591/0, +624/0, +615/−3 | 0.091, 0.092, 0.104 | +73, +61, +62 /0 | +37, +31, +25 /0 | +640, +661, +668 /0 | +88/0, +104/−2, +76/0 | +43/0, +49/−2, +33/0 | 0 |
| host, one pass | +63, +61, +76 /0 | 0.005, 0.004, 0.004 | +27, +27, +26 /0 | +37, +31, +25 /0 | +640, +661, +668 /0 | +8, +33, +15 /0 | +5, +13, +12 /0 | 0 |
| small | +25, +18, +32 /0 | 0.003, 0, 0.002 | +10, +9, +12 /0 | +24, +21, +13 /0 | +238, +265, +260 /0 | +2, +6, +2 /0 | +1, +1, +3 /0 | 0 |

(`raw` decodes nothing in either.) The 50% point of `sweep` moves from
about −19.18 to −19.49…−19.52 dB (host and one pass) and by −0.12 to
−0.14 dB for small. `paired_bench compare --partial --gain` passes on 32
of 33 set records; it fails `cap1` `masked` on its paired CRC-failure
test (10 slots up, 1 down, limit 6.6): a later-pass knock-on of the
changed residual, not a false decode. The second attempt adds belief
propagation trials, and the implementation will count their CRC
failures in the report too, so that test measures added trials, not
false decodes. It is therefore reported in this round, not judged
(criterion T1 below); false decodes are judged by count (F1, F2).

800 WAV slots: host +54 decodes, all in the reference's output, none
lost; one pass +21, small +3, all matched, none lost; `--raw` as plain.
OSD-1 runs per `crowded` slot (both attempts, host): 13.91, 13.89,
13.74 (n = 13.85; T by the rule is still 31, bound 4.88 × 10⁻⁶).

x86-64 user instructions (`perf`), C against B, on the 800 WAV slots:
host +3.6% (the 300 sparse slots, no signal or one, +7.4%; the others
+2.8%); host one pass +3.4% (+6.9%, +1.1%); small +2.6% (+5.4%, +0.8%).
The sparse slots cost most: there nearly all 10 best candidates are
noise and fail both attempts. A76 time is measured at the freeze.

### Freeze point

The round is frozen by one commit on this branch that:
- holds the implementation C and its tests, with CI passing on every
  commit;
- shows C's records and outputs on the development data above equal to
  the development prototype's (decodes, passes and reports; timings
  removed), so the numbers here are C's;
- records C's SHA (never edited afterwards), the SHA-256 of B's and C's
  `paired_bench` and `cat-ft8-decode` (x86-64, and AArch64 aligned
  builds), the scripts out of tree pinned by SHA-256, the development
  bounds below, and the A76 development timing on `main` (C1's rules;
  if C1 fails on `main`, R drops to 5 once and the development run is
  redone; if it fails again, the round stops with no acceptance data
  made);
- re-checks every acceptance name unused, on this host and on the A76
  host.

After it, a second commit records the generated acceptance audio's
hashes and the reference decoder's outputs on it (below). No output of C
on acceptance data exists before both.

Development bounds (from the dry run, applied as below): L_dev (the
worst block's lost on crowded+wide+fading): host 3, one pass 0, small 0;
so L1 allows host 4, the others 3. Q_dev (lost on quiet2+quiet4): host
2, the others 0; so L4 allows 3. G_dev (the worst block's pooled new
decodes per slot, host three passes): 0.2955, at or below −17 dB 0.0905;
so G3 needs 0.1478 and 0.0453. S_dev (the development spread set, host):
62/360 = 0.1722, so G1 needs 78 of 900; K_dev = 62/138 = 0.449, so G2
needs 0.225; small S_dev = 35/360 = 0.0972, so G4 needs 44.

### Freeze record (2026-11-10)

**C** is 84b03d9 (363e7af, 5b56a20, de53cbe, 84b03d9 on c3b23ac), with
every CI step passing locally on every commit. 5134be0 adds tests and doc comments only:
its release binaries' loaded sections (`.text`, `.rodata`,
`.data.rel.ro`, `.eh_frame`, `.gcc_except_table`) equal 84b03d9's byte
for byte, only symbol-name hashes and the build ID differ, and its
Cortex-M33 images, flash, RAM and frames are identical. **B** is
363e7af's library (387f343's) with the level sets; B's binaries were
built from an earlier form of the same port that builds the same slots
(only how the bench tool names the level sets' kind differs). The
acceptance runs use exactly these binaries (aligned builds as in C1):

| Binary | B | C |
|---|---|---|
| x86-64 `cat-ft8-decode` | b2497e9c47c102e04e75d295b3b959588aea1272913d5e507ede251f31183ebe | a7f2f9343daaf31a1d968ffbbb78f8a7bf2f2a3748342e7de1f8a5d4df76921a |
| x86-64 `paired_bench` | 6d9b78117232f8fb2623e9c48bb60b487f5612f7a35e7d8d358121dba2f7680d | a97931d6c3a00e8ed3352970e53d626c43c94b0832834f493a42cb4671746f11 |
| AArch64 `cat-ft8-decode` | 5d8774ccbc5b2c81cc57dd46b623562c9ecc73a7b194473251841bc910ef83fe | 6db70ac7651d56058f4b9ed85160eadf7d7ea3c17d83e1b96da47c5fdf744ebc |
| AArch64 `paired_bench` | f426ad231c353903b706a658eafcc89efb2ecc9273b0dc21ac87de018b47952b | 74f49efbef28cde70498097512914ee38b47a79857d47e9d58d3fed25fac1da7 |
| Cortex-M33 small image | ee1871213211d58a59e4bb147fc21a46a61321308e20abfd21b1fb24b6cf0acd | 5a3ce65bf758402b5be4b17acbdc41d212e7de6c182e0d70584973dc089664dc |
| Cortex-M33 host image | 17b3de1b349490ea217a4a3463ff61112b83453a13af8a5448b241b3557a3856 | 7de9a10bb5fca3c9dfaa6bbaed4f7d9efa5542366e723113fed17b5a3a34545a |

The scripts out of tree (generation, comparison, timing, emulation and
the spread wrapper) are pinned by one manifest of their SHA-256s, itself
SHA-256 5ed6116394542e6548ff31e5fba4e3917f12922f2c1f4d177d4702948dc2ee50;
`ft8sim` is from WSJT-X 3.0.0-rc1.

**C against the prototype.** Equal on the off-air recording, the
development spread set, the Watterson set, the corpus seed-1 sets, the
empty-block calibration, the bench in one pass and small, and the WAV
slots in one pass and small. 21 differ: 19 bench records (host, three
passes: 6, 6 and 7 on `main`, `cap1`, `cap2`) and WAV slots s0222 and
s0239 (host, plain and `--raw`). The prototype inferred tier 2 (more than
21 hard errors after 30 rounds); that also caught belief propagation
decodes converging on the last round, which it then held back from
subtraction, and missed tier-2 decodes where belief propagation had
stopped early. A copy of C with only that inference reproduces the
prototype exactly. C's explicit flag is the rule this plan states, so C
is the reference and the numbers below are C's. Separately, C ends the
passes on what will be subtracted: one record (`cap1` host `masked`
1397) lists a weak decode and a tier-2 decode after pass 1 and now
stops there (weak lone decode), its tier-2 entry unconfirmed (same
payloads, other fields); 62 host records run fewer passes, 61 of them
passes that subtracted nothing. de53cbe's message says that change
"changes no decode"; that is wrong for this record. Its flash figures
are against c3b23ac, not its parent (against 5b56a20: +1 460 B small,
+1 516 B host).

**C's development bounds** (replacing the dry run's above): host lost
0 on crowded+wide+fading in every block (the prototype 3 on `cap2`),
one pass and small 0: L_dev 0 for all, so L1 allows 3 for every
configuration. Q_dev 0 for all (the prototype host 2): L4 allows 3.
G_dev 0.2955, at or below −17 dB 0.0905 (G3 0.1478 and 0.0453); S_dev,
K_dev and small S_dev unchanged (G1 78, G2 0.225, G4 44).

**T and n.** C's empty-block calibration gives the same filtered
counts (30: 11, 31: 16, 32: 24 in 68 999 999 runs) and C's `crowded`
host records n = 13.848 (13.910, 13.895, 13.738): bound 4.88 × 10⁻⁶ at
31, so **T = 31**. n, M and n_c in F2 count the candidates OSD-1 ran
on, once each, whichever attempt's soft bits it used; "both attempts"
above means that. The report's `crc_failed` counts both attempts' CRC
failures (F2-small and T1 use it), `bp_rounds` both attempts' rounds,
and a record's `osd` marks a decode whose last stage was OSD-1.

**Definitions fixed now, before any acceptance data** (open in the text
above; decided after the development measurements and applied
unchanged):
- C1, marginal row: B's pass-3 ms per new decode on the same pooled
  records (pass-3 time per slot ÷ pass-3 new decodes per slot).
- C1, sparse rows: the 300 WAV slots with index mod 8 in {0, 1, 2};
  per slot the median of 3 runs' `total_seconds`, then the mean.
- C2, the pinned inputs: WAV slots s0000, s0086, s0174, s0180, s0407,
  s0446, s0748 (X1's seven).
- M1, maximum resident size: per configuration, the largest over the
  800 WAV slots of each slot's median of 5 runs, address randomisation
  on, x86-64 and A76. Chosen after a single development run on the A76
  read 464 KB more for C small with randomisation off; B had the same
  outlier in another configuration, and 20 repeats of both slots gave
  equal sizes for B and C.

**A76 development timing on `main`** (C1's rules; 14 runs, all valid):

| Row | B | C | Change | Bound |
|---|---|---|---|---|
| host, 200 crowded 40-signal slots | 74.20 ms | 75.40 ms | +1.62% | +5.0% |
| host, 300 sparse WAV slots | 24.108 ms | 25.937 ms | +7.59% | +8.0% |
| host one pass, crowded | 16.50 ms | 16.50 ms | +0.0% | +5.0% |
| small, crowded | 10.10 ms | 10.10 ms | +0.0% | +6.0% |
| small, sparse | 11.990 ms | 12.597 ms | +5.06% | +8.0% |
| marginal, pooled crowded+wide+fading | B pass 3: 15.93 ms per new decode | 7.08 ms per new decode | – | ≤ B |

(Against `slotcost`'s pass 3 on the crowded 40-signal slots, 7.54 ms, the
marginal row is also within.) R stays 10. Cortex-M33 (emulated, the
seven slots): instructions per slot ×1.0036 (worst slot ×1.059),
first-attempt soft bits ×0.972, flash +1 444 B small and +1 516 B host
against 1 536, static RAM equal, largest frames unchanged, `osd_decode`
+8 B, one new 232 B frame, no FMA or `f64` helper, `check.sh --stack`
passes; deepest measured stack path 5 504 → 5 600 B (reported).
`peak_bytes` equal on every line. AArch64 records and outputs equal
x86-64's for B and C (9 bench records, 800 WAV slots × 4 modes), and
the tests pass on the A76. Every acceptance name re-checked unused on
both hosts on 2026-11-10.

### Acceptance data (reserved; checked unused 2026-11-09)

- Bench gain block **`snsa1`** (spare `snsa2`, used only under a new
  plan): `crowded` 600, `wide` 800, `fading` 600, `masked` 1 500,
  `sweep` 15 000, `edges` 1 300, `quiet2`, `quiet4`, `loud`, `raw` 600
  each (the level sets from an earlier experiment, ported to this branch as a
  bench-only commit that leaves every existing set's records unchanged).
- Empty blocks **`snsa1e0001`–`snsa1e3000`** (6.9 M slots).
- Corpus seed **101** (spare 102): the `sweep`, `dt`, `freq` and
  `crowded` synthetic sets regenerated with seed 101 into a new directory.
- **`spread-a1`**: one signal per slot, `ft8sim` Watterson channel
  (delay 1 ms), fdop 0.5/1/2 Hz × −18/−16/−14 dB × 100 slots (the main
  grid, 900), plus fdop 0.2 and 3 Hz at −16 dB × 100 (reported).
- **`spreadlow-a1`**: fdop 1 and 2 Hz × −26 and −24 dB × 500 (2 000;
  for false decodes: the candidates sit on real signals too weak to
  decode, the case empty slots cannot test).
- The 800 WAV slots with the pinned reference outputs and matcher.
- The corpus's seed-2 sets are not used.

Both spread sets are made by the synthetic-set generator's own renderer, unchanged,
through a small wrapper that sets the grid (both pinned by SHA-256, the
`ft8sim` package version recorded). `ft8sim` draws the channel at
random, so the audio cannot be made again: it is generated once after
the freeze, every WAV hashed, the directory made read-only, the
reference decoder run once at depth 3 and 2 with its outputs hashed, and
those hashes committed before C is run on it. A lost file voids the set.

Configurations `host`, `host,passes=1`, `small`; B (the base) and C.

Recorded: decodes per set, pass and configuration; gained, lost and
moved; false decodes by pass; recovery per 2 dB bin (bench) and per
(fdop, SNR) point (spread); 50% points; the spread sets against the
reference, with K = (C − B)/(J − B) (J the reference's count); A76 CPU
per configuration and stage; Cortex-M33 emulated instructions; memory
(`peak_bytes`, maximum resident size, M33 flash, RAM and frames); OSD-1
and second-attempt runs per slot. Reported only: the off-air recording,
the corpus seed-1 sets, x86-64 timing, per-stage CPU, the
classification of changes.

### Acceptance data as generated (2026-11-10)

Generated after the freeze, before any run of B or C on it: `spread-a1`
(900 slots, seed `spread-a1`), its reported points (fdop 0.2 and 3 Hz
at −16 dB, 200 slots, seed `spread-a1x`), `spreadlow-a1` (2 000 slots,
seed `spreadlow-a1`) and the corpus seed-101 sets (`sweep` 1 050, `dt`
210, `freq` 150, `crowded` 80), none clipped; every file hashed, then
the reference decoder (WSJT-X 3.0.0-rc1 `jt9`) run once at depth 3 and
2 on the spread sets. One manifest of every set's and every reference
output's SHA-256 has SHA-256
dbaee03c7c9dd9082d9fc6d74c953b452bc3c4d6469987e12402fbf8f20915a4. The
files' write protection is not enforced by their file system, so these
hashes are checked before and after every run; a mismatch voids the
set.

The reference, decoded of sent (depth 3 / depth 2): `spread-a1` 808 /
787 of 900, `spread-a1x` 184 / 182 of 200, `spreadlow-a1` 0 / 0 of
2 000. By point on the main grid, depth 3 (J) / depth 2, 100 each:

| fdop | −18 dB | −16 dB | −14 dB |
|---|---|---|---|
| 0.5 Hz | 84 / 74 | 100 / 97 | 100 / 100 |
| 1 Hz | 72 / 67 | 97 / 96 | 100 / 99 |
| 2 Hz | 57 / 57 | 98 / 98 | 100 / 99 |

and at −16 dB, 0.2 Hz 95 / 93, 3 Hz 89 / 89. J = 808 is scored as the
development reference was (316 of 360): two correct decodes the
reference printed with a trailing "?" marker (one each at 0.5 and 1 Hz,
−18 dB) count as misses; counting them would give 810. Fixed before C
is run: G2 uses J = 808.

### Criteria (C against B; applied mechanically)

| ID | Criterion | Pass if |
|---|---|---|
| F1 | No new false decodes on signal data | 0 in every set, pass and configuration above (with `spreadlow-a1`, the level sets and the WAV output: a gained WAV decode not in the reference's output counts as false) |
| F2 | Empty slots | host: U95(F) × n_c / C_a ≤ 1 × 10⁻⁵ on `snsa1e0001–3000`, F the new false decodes, C_a the OSD-1 runs counted there, n_c the OSD-1 runs per slot of C on `snsa1` `crowded`; small: belief propagation CRC failures per slot ≤ 2 × B's |
| G1 | Spread gain | `spread-a1` main grid, host: gained − lost ≥ ⌈0.5 × S_dev × 900⌉; at each fdop gained ≥ lost |
| G2 | Against the reference | K on the `spread-a1` main grid ≥ 0.5 × K_dev |
| G3 | Bench gain | pooled `snsa1` crowded+wide+fading new decodes per slot (host, three passes) ≥ 0.5 × G_dev, and at or below −17 dB ≥ 0.5 × its development value |
| G4 | Small | `spread-a1` main grid, small: gained − lost ≥ ⌈0.5 × S_dev,small × 900⌉ |
| L1 | Losses | per configuration, lost on crowded+wide+fading ≤ max(3, ⌊1.5 × L_dev⌋); `masked`, `edges` ≤ 2 each |
| L2 | Clean sets | `sweep` and corpus sweep 50% points not worse by more than 0.05 dB (`compare --gain`); corpus crowded, dt, freq lost ≤ 2 each |
| L3 | Per bin | each 2 dB bin over crowded+wide+fading+masked, and each fdop of `spread-a1`: b − c ≤ 3·√(b + c) |
| L4 | Level sets | quiet2+quiet4 lost ≤ max(3, ⌊1.5 × Q_dev⌋) and lost − gained ≤ 2; `loud`, `raw`: F1 and no panic, the rest reported |
| T1 | Bench tool | `paired_bench compare B C --partial --gain` PASS on every bench set except `loud` and `raw`, with its paired CRC-failure test reported, not judged (above) |
| W1 | 800 WAV slots | no slot loses a decode B has (each configuration, plain); every gained decode in the reference's output (F1) |
| C1 | A76 CPU | `slotcost`, aligned builds, rounds B C then C B, the mean of both: host three passes ≤ +5.0% on `snsa1`'s 200 crowded 40-signal slots and ≤ +8.0% on the 300 sparse WAV slots (no signal or one); host one pass ≤ +5.0% crowded; small ≤ +6.0% crowded and ≤ +8.0% sparse; and (C − B ms per slot) ÷ (new decodes per slot) on the pooled gain slots ≤ B's pass-3 ms per new decode |
| C2 | Cortex-M33 | small image: emulated instructions per slot on the pinned inputs ≤ 1.10 × B's; first-attempt soft bits per call ≤ 1.05 × B's; flash ≤ B's + 1 536 B per image; static RAM ≤ B's; no frame above B's + 64 B; no FMA, no `f64` helper; `check.sh --stack` passes |
| M1 | Memory | `peak_bytes` equal to B's in every profile line; maximum resident size ≤ B's + 64 KB |
| X1 | Determinism | C's A76 records equal C's x86-64 records (timings removed); the M33 emulated decodes of the seven WAV slots equal x86-64's; the pinned decode hashes pass on every CI target |
| X2 | First attempt untouched | every candidate the first attempt decodes in B is decoded the same in C where the residual is the same (pass 1 everywhere) |

PASS if every row passes; otherwise FAIL. Nothing is reinterpreted and
no bound is re-tuned after the data.

**Void runs and retries.** A deterministic run that does not finish (a
tool or I/O error, a truncated output) is void and repeated once into a
new directory with the same binaries; a second void leaves the round
incomplete. An A76 run is valid only if every throttle sample reads 0x0
at 2 400 MHz; a void run is repeated once after the bench recovers (a
reboot is the maintainer's call); a second void leaves the round
incomplete, with no verdict. If a C1 bound is exceeded by less than the
larger of 1.0 ms and B's own spread between its two rounds, one second
pair of builds (a layout change outside `cat-ft8`) decides alone. No
second block after a FAIL without a new plan and the maintainer's
recorded decision.

**On PASS:** the maintainer sees the decode change (per set, per SNR
bin, per spread point, against the reference, with CPU and memory)
before anything merges. Then a fast-forward merge; the docs
(`DecodeConfig::retry`, `OsdConfig`'s tiers, the decode command's
options, the crate docs); an ADR 0024 amendment (dated): the
level-to-amplitude table in rule 3's list, the second attempt, the
two-tier acceptance and its calibration, the false-decode budget and the
measured rate, tier-2 decodes not subtracted, and the acceptance
numbers. After N1, `spread-a1` becomes the standing spread set: every
later round that changes results runs it (host and small) and must not
lose there (lost − gained ≤ 2·√(lost + gained)), with K not lower than
the merged head's by more than 0.03; new gains are claimed only on that
round's own fresh spread set.

**On FAIL:** nothing merges; the branch is kept; the failed rows are
recorded as measured; the programme continues with N2 on the base, with
the spread set as above. **Incomplete:** nothing merges; the next step
is the maintainer's.

### Interactions with the rounds after the programme

Each re-derives its development bounds on the merged head and runs the
standing spread set. The early belief propagation stop is judged on
spread as well (faded signals converge slowly: 5 of the 72 off-air
decodes took more than 10 rounds, against 3.4% on clean sets; and the
second attempt is where spread decodes now come from): its criteria
include at most 2 lost per fdop on its own fresh spread set. The 16-bit
residual must keep the subtraction accurate (later-pass gains depend on
it). Later passes near decodes stay neutral only if "near" is at least
about 50 Hz (two off-air pass-2 decodes sit 44–47 Hz from a subtracted
signal). The pass-3 cap is expected neutral.

### After N1 (each its own round, planned when reached)

Estimates from the 23 off-air misses left after N1 on development data
(most at the reference's SNR ≤ −19 dB, 6 of them a-priori decodes in
the reference's output, 3 at dt −2.2 s, several at −12…−7 dB near other
signals);
not evidence.

- **N2, stronger decoding for spread and weak signals.** Multi-symbol
  detection (QEX §6, two- and three-symbol blocks) for the second
  attempt; OSD-2 restricted to the least reliable basis bits (a list of
  at most 512); more rounds (30 → 50) on the second attempt. The
  remaining gap is about 2 dB on clean signals (sweep 50% −19.2 against
  the reference's −21.2) and about 3 dB at −18 dB spread. Budget (A76,
  host three passes): +15 ms on a crowded 40-signal slot, +10 ms on a
  sparse slot, and ms per new decode below pass 3's; small +10% M33
  instructions. Planned 2026-11-11: section "N2" below (three-symbol
  blocks only, as a third attempt; OSD-2 over the 32 least reliable
  basis rows; more rounds dropped).
- **N3, a-priori decoding**, from the published message format only:
  hypotheses CQ in the first call field; the own call; own and other
  call (QSO state); the whole of the QSO's next expected messages; call
  pairs from recent decodes. Known bits' soft values set to a fixed
  multiple of the mean magnitude before belief propagation and OSD-1,
  only on failed candidates of rank below R and only for hypotheses the
  caller enables. API: a borrowed `&DecodeHints` on the pass calls (own
  call, other call and QSO state, a bounded slice of recent calls or
  pairs in the caller's storage, flags per kind); `no_std`, no heap;
  each decode reports the hypothesis it used. Each kind gets its own
  counted calibration on empty slots with realistic hint lists, its own
  acceptance distance over the unknown bits, and a share of the budget.
- **N4, time and sync coverage.** dt down to −2.5 s: a signal 2.2 s
  early has its first 11 symbols before the audio (the first sync block
  and 4 data symbols); sync on the two remaining blocks, and OSD-1's
  distance over non-erased bits. Candidates buried by strong
  neighbours: sync scores normalised by local noise, with a
  neighbour-suppression rule before the cut.

| Round | Off-air misses recovered (est.) | Of 109 (est.) | Development spread set, share of the reference's count | Host CPU, A76 (est.) |
|---|---|---|---|---|
| base | – | 72 | 56% (178 of 316) | – |
| N1 | +14 (development: 86) | 86 | 76% (240 of 316) | +3–7% (x86-64 instructions) |
| N2 | +4 to +7 | 90–93 | 85–90% | +10–20% |
| N3 | +5 to +9 | 95–102 | unchanged (no hints) | +3–8% |
| N4 | +2 to +4 | 97–106 | unchanged | +2–5% |

**New off-air recordings, frozen before any tuning sees them.** Per
round: two sessions of 20 minutes on different days (at least 160 slots
and 600 reference decodes), recorded before that round's freeze, used
once by that round (reported for N1, judged from N2 on: lost − gained ≤
0 against the reference's list and no new decode outside the reference's
depth-2 and depth-3 output), then development data. For the programme's
claim: four sessions of 30 minutes (at least 480 slots and 2 000
reference decodes): a busy 40 m evening (25 or more reference decodes a
slot), 20 m by day, a high-band opening over polar or long paths, and a
quiet band with weak signals; the same radio and audio chain, and a
second radio if available. The claim is at least 92% of the reference's
depth-3 list, every extra decode listed. Each recording is kept apart from
the development recordings and held back until after tuning, its WAV
hashes recorded at once, the reference decoder run once at depth
2 and 3 with its outputs hashed and committed; no build of this decoder
reads it before its round's run.

## N2: multi-symbol detection and OSD-2 for spread and weak signals (planned 2026-11-11)

The second round of the sensitivity programme. It changes results;
nothing in it has been run on acceptance data. Every number below is on
development data and says so; base 70420ea (N1 merged), called B.

### Why

After N1 the host decodes 86 of the reference's 109 on the off-air
recording, 240 of the reference's 316 on the development spread set,
and 86 of 119 on the corpus Watterson set (all development data). The
gap left is at the weak end: at −18 dB spread the host decodes about a
third of the reference's count, and on clean signals the sweep's 50%
point (about −19.5 dB) is still about 1.7 dB short of the reference's
(−21.2 dB).
N1's findings name that gap as N2's ("Not measured", the spread sets'
weak end). The soft bits from one symbol at a time throw away the
phase continuity across neighbouring symbols that a coherent detector
over several symbols uses (QEX §6), and OSD-1 stops at one flipped
basis bit. N2 adds both, where N1's two attempts have already failed,
for the host presets only.

### What development data showed before the change was fixed

x86-64 unless said, development data only: the bench blocks `main`,
`cap1`, `cap2`, the empty blocks `qv0000`–`qv2999` (6.9 M slots), the
corpus's seed-1 sets, the off-air recording, the corpus Watterson set,
the 800 WAV slots, and the 360-slot development spread set. N1's
acceptance data (`snsa1`, `snsa1e0001`–`snsa1e3000`, corpus seed 101,
`spread-a1`, `spread-a1x`, `spreadlow-a1`) has been seen and is
development data now. Base 70420ea.

- **Multi-symbol detection over three-symbol blocks** (below, item 1)
  recovers spread and weak signals both attempts of N1 miss: the
  development spread set 240 → 272 of the reference's 316, most at
  −18 dB (1 Hz: 3 → 14 of 40).
- **More belief propagation rounds (30 → 50)** on the second attempt:
  no gain on the development spread set, the off-air recording or the
  Watterson set. Dropped.
- **A 1+3-symbol variant** (single-symbol soft bits combined with the
  three-symbol ones) cost 16.67 ms per new decode on the A76, above B's
  pass 3 (15.53 ms per new decode). Dropped.
- **The tier-2 limit for the new decodes was chosen after seeing
  development data.** At 30 or 31 (N1's limit) the new attempt produced 2
  false decodes on signal data; at 28 it produces none. On the empty
  blocks, by N1's counting rule (below), the total bound is 6.75 × 10⁻⁶
  per slot at 28, 8.14 × 10⁻⁶ at 29 and 1.11 × 10⁻⁵ at 30. 28 is not
  the result of a rule fixed before counting, and the empty-block bound
  at 28 is development evidence only.
- **The sync threshold 3000 was chosen after seeing development data.**
  It keeps 100% of the gain on every development set; it limits the new
  attempt to candidates with some sync evidence. Like the limit above,
  the acceptance data is the first fresh test of it.
- **The small preset is unchanged by design.** On the Cortex-M33 there
  is no slot audio at the candidate stage, so the new attempt cannot
  run; the N2 path is compiled out of the small configuration and the
  Cortex-M images.

### The change (fixed)

For the host presets only (host three passes and host one pass: the
presets that give the slot's audio to the candidate stage). Everything
N1 does is unchanged up to the point where N1 gives up on a candidate.

1. **Multi-symbol attempt on failure.** When N1's amplitude second
   attempt fails on a candidate of rank below **R = 10** in its pass
   whose sync score is at least **3000**:
   - Per candidate, the slot audio is mixed down so that the signal sits
     at tone 3.5 (between the fourth and fifth tones), filtered by a
     119-tap triangle filter, and decimated by 60, giving 32 points per
     symbol. The frequency offset left after the candidate's refine is
     corrected from its Costas arrays.
   - Per symbol, 32-point sums per tone, with each tone's sinc² droop
     corrected; over each block of three symbols, coherent sums over
     every tone triple, the power of each sum as the metric, and soft
     bits by max-log over the block's hypotheses.
   - Only `f32` `×` and `+` and existing tables: no FMA, no `f64`, no
     square root (ADR 0024, rule 3).
   - One belief propagation attempt at 30 rounds on those soft bits;
     then OSD-1 on them, tier 1 at dH ≤ 21, tier 2 at 22 ≤ dH ≤ **28**
     (plain standard messages only, N1's filter).
2. **OSD-2 on the amplitude attempt.** Where N1's amplitude attempt runs
   OSD-1, an order-2 search over the **32** least reliable basis rows
   runs first (the 496 pairs of those rows), with tier 1 at dH ≤ 21 and
   tier 2 at 22 ≤ dH ≤ 28 (plain standard only); if it accepts nothing,
   OSD-1 runs exactly as in N1 (tier 2 at T = 31). The first attempt's
   OSD-1 is unchanged.
3. **N1's subtraction rule covers every tier-2 decode,** whichever
   attempt or order found it: listed, not subtracted until a later
   decode of the same payload that does not rely on tier 2 confirms it.
4. New options, off by default; with them off every output is
   byte-identical to B's. The host presets turn them on in one commit
   of their own. `SMALL` and the Cortex-M builds do not contain the
   code.

### Development results of the fixed change (x86-64)

A development prototype, kept off this branch, implements the fixed
change; its decodes are what C must reproduce at the freeze. Called D below.

| Data | B | D | Reference (depth 3) |
|---|---|---|---|
| off-air recording (of the reference's 109), host / one pass / small | 86 / 81 / 73 | 90 / 87 / 73 | 109 |
| development spread set (360), host | 240 | 272 (K = 32/76 = 0.421) | 316 |
| corpus Watterson set (180), host | 86 | 92 | 119 |
| corpus seed 1, host: crowded, sweep | – | +58/0, +32/0 | – |

Development spread set by point, host B → D (of 40; the reference as in
N1): 0.5 Hz: −18 dB 16 → 22, −16 dB 30 → 34, −14 dB 40 → 40; 1 Hz:
3 → 14, 35 → 38, 40 → 40; 2 Hz: 6 → 11, 32 → 34, 38 → 39.

Bench, D against B, host three passes (gained/lost on `main`, `cap1`,
`cap2`):

| Set | main | cap1 | cap2 |
|---|---|---|---|
| crowded+wide+fading | +1174/−1 | +1170/−2 | +1134/−1 |
| masked | +137/−1 | +148/0 | +129/0 |
| edges | +13/0 | +26/0 | +29/0 |
| sweep | +1270/0 | +1240/0 | +1279/0 |
| quiet2+quiet4 | +271/0 | +314/0 | +259/0 |
| loud | +138/0 | +150/−1 | +137/0 |

Pooled crowded+wide+fading, the worst block: 0.567 new decodes a slot,
0.2230 at or below −17 dB. `raw` decodes nothing in either. Every lost
decode comes from a changed residual in a later pass, none from pass 1.
Host one pass, crowded+wide+fading: +138, +159, +147, none lost. Small:
identical to B on every set. Sweep 50% point, host: −19.492 → −20.174,
−19.508 → −20.141, −19.516 → −20.167 dB; corpus seed-1 sweep −19.571 →
−20.385 dB. L3 (per bin) passes. First attempt: of about 73 100 pass-1
entries per block, 1, 4 and 3 differ, each only in the fields (frequency,
time, counts) taken from a later confirming decode of the same payload
under item 3; none is lost. `paired_bench compare --partial --gain`
passes on every set but `main` `masked` and `cap2` `sweep`, which fail
only its paired CRC-failure test (the added trials, as in N1).

800 WAV slots: host +130, one pass +24, none lost, every gained decode
among the messages the generator transmitted. (These slots are a
synthetic set its generator renders again byte for byte, so the
transmitted messages are known; the reference decoder misses 11 of
them, one of those printed only with its a-priori marker. That is why
F1 below judges the WAV slots against the transmitted messages, not the
reference's output as in N1.)

Empty blocks `qv0000`–`qv2999`, N1's counting rule: M = 68 999 999
OSD runs, n = 13.7956 per `crowded` slot, F = 24 accepted codewords
(N1 alone 16, 4.86 × 10⁻⁶ per slot), so the total bound U95(F) × n / M
is **6.75 × 10⁻⁶** per slot; N2's 8 events alone 2.89 × 10⁻⁶.

Cortex-A76 (aligned builds, rounds B D then D B, all valid): host
crowded +3.45 ms (+4.6%), host sparse +2.79 ms (+10.8%), host one pass
and small +0; pooled crowded+wide+fading 8.41 ms per new decode against
B's pass 3, 15.53 ms. On the sparse slots, by stage: soft bits +1.52 ms,
belief propagation +0.72 ms, OSD +0.58 ms. A76 records equal x86-64's.
Cortex-M33 (emulated, the seven slots): small flash +88 B, the
`decode_a_slot` frame +8 B, instructions per slot ×1.0024, deepest
measured stack 5 544 B (B 5 600). `peak_bytes` equal on every line;
maximum resident size at most +44 KB on x86-64, +0 on the A76.

### Implementation

A clean branch from `feat/cat-ft8`; the prototype's history is not
merged. One thing per commit, CI passing on each: the option plumbing
(off, outputs byte-identical), the decimated signal and its tests, the
three-symbol soft bits and their tests, the new attempt, OSD-2, then
one commit that turns the options on in the host presets. Then reviews
of the whole change, a fix round for what they find, and the freeze.

### Freeze point

As N1's: one commit that holds C and its tests; shows C's records and
outputs on the development data above equal to the prototype's
(differences explained as N1's freeze record did); records C's SHA, the
SHA-256 of B's and C's `paired_bench` and `cat-ft8-decode` (x86-64 and
AArch64 aligned builds) and of the Cortex-M33 images, the scripts out of
tree pinned by SHA-256, the development bounds (below, re-derived from
C's own records if they differ from D's), n re-measured on C's
development `crowded` records with the empty-block bound recomputed, and
the A76 development timing on `main` under C1's rules. If the
recomputed bound exceeds 1 × 10⁻⁵ or C1 fails on `main`, the round
stops with no acceptance data made and the next step is the
maintainer's. The freeze re-checks every acceptance name unused, on
both the x86-64 and the Cortex-A76 test machines.

**Off-air first.** The freeze cannot happen until both new off-air
sessions (below) exist: recorded by the maintainer, hashed, run through
the reference decoder once at depth 2 and 3, and those hashes
committed.

After the freeze, a second commit records the generated acceptance
audio's hashes and the reference decoder's outputs on it. No output of
C on acceptance data exists before both.

Development bounds (from D; fixed now): L_dev host 2, one pass 0, small
0; Q_dev 0. G_dev (the worst block's pooled new decodes a slot, host
three passes) 0.567, at or below −17 dB 0.2230. S_dev (development
spread set, host) 32/360; K_dev 0.421. Small: none (unchanged by
design).

### Freeze record (2026-11-14)

**C** is adef925 (58a18ce, 1181adc, 6420098, 9ac5ae5, 830f467, 31ebf76,
728354e, 16f27ce, adef925 on e0b41b3), with every CI step passing
locally on the tip. **B** is 70420ea (N1 merged). The acceptance runs
use exactly these binaries (aligned builds as in C1, one `Cargo.lock`
for both; C's `paired_bench` names its commit at build time):

| Binary | B | C |
|---|---|---|
| x86-64 `cat-ft8-decode` | f1e6d11ede058d2d9876fc439f94b2788de60ded08f8d00220b232b252563e03 | 17e96edc572812655c9398a65868ec0702320d5e6afb667e9d560735c9781999 |
| x86-64 `paired_bench` | 2752f55a4c939e0f494ab9befb880df3ff7326160d293e77e11a35d547307cdd | 51b0a59a907aff0e770ec8ca0482b0fa6b01f0f37eacd233e4dc6b93dd612559 |
| AArch64 `cat-ft8-decode` | b70922b4aa3beea4db6b83382ce5b4110cac4738b67664ae936b68b1b927f18b | f507496c0eeec1411b009f32fb8d22d1cf019183778603ce529faa988a8e4fdf |
| AArch64 `paired_bench` | 9e1ee42e0ad4cfd81b301c3936b43f664c78f34129b09b826a3697e36530ebf6 | 7f06cfe206227eaef178ae3bc030e524d09e1112345849a2957952cf4c8888dd |
| Cortex-M33 small image | 810be48752f41f74621abc2c8f4e45a2674b037420ba71a2ac70f2f591ea99f6 | 4e2cbf672402582c8380f8c1207d22fdbd0d27253aa10914ec9911fc4839c7f0 |
| Cortex-M33 host image | 8d22319efc862e7bd897ca955659b2e69013afa345104ad2559128a012fa615c | aa6331d1d31d4842542679535441c9a8df0d1eaef68663146c40ed5ea1886e16 |

The scripts out of tree (builds, comparison, timing, emulation, the
empty-slot count's driver, and the generation of the acceptance data
through N1's spread wrapper and the synthetic-set generator, both
unchanged) are pinned by one manifest of their SHA-256s, itself SHA-256
bd63e836a274260fc94cbf63507cc3d5f7edb656692345bf0f391d750ebc04c3;
`ft8sim` and `jt9` are from WSJT-X 3.0.0-rc1, the same files as N1's.

**C against the prototype.** Every decode is equal on all the
development data above: the 800 WAV slots (host and host one pass, byte
for byte), the development spread set, the off-air recording, the
corpus Watterson set and seed-1 sets, and the bench blocks `main`,
`cap1`, `cap2` in both host configurations; `small` is byte-identical
to B's everywhere. The bench records differ from the prototype's only
in fields the fix round changed on purpose: the outcome codes of
messages not decoded (29, 24 and 12 host slots on `main`, `cap1`,
`cap2`: C classifies the last pass's failures with the slot's audio, so
a miss's outcome names the attempt that ran last); `crc_failed`, now a
count of every attempt's CRC failures (larger in 11, 10 and 6 host
slots, 8, 10 and 4 one-pass slots); the prototype's `second_attempts`,
now `second_attempts` plus `msd_attempts`; the new keys `msd_attempts`,
`osd2_runs`, `msd` and `osd2`; and the stage names in `seconds`. The
aligned builds' outputs equal the unaligned builds' on every bench
record and WAV slot, for B and for C.

**C's development bounds** are the prototype's (above), unchanged:
host lost on crowded+wide+fading 1, 2 and 1 (L_dev 2), one pass and
small 0; Q_dev 0; G_dev 0.567 (`cap2`), at or below −17 dB 0.2230;
S_dev 32/360, K_dev 32/76 = 0.421. G1 40, G2 0.211 and G3 0.2835 and
0.1115 stand.

**n and the empty-slot bound.** C's `crowded` host records: 24 832 OSD
runs over 1 800 slots, n = 13.7956 (13.8167, 13.8200, 13.7500). C's
`paired_bench osdlater host` on `qv0000`–`qv2999` (6.9 M slots):
M = 68 999 999 OSD runs, F = 24 (order 2: 6, OSD-1: 16, multi-symbol:
2; by distance 26: 2, 27: 5, 28: 5, 29: 1, 30: 6, 31: 5). The total bound
U95(F) × n / M is **6.748 × 10⁻⁶** per slot (N1's stage alone, F₁ = 16:
4.859 × 10⁻⁶), within 1 × 10⁻⁵.

**A76 development timing on `main`** (C1's rules; 14 runs, all valid):

| Row | B | C | Change | Bound |
|---|---|---|---|---|
| host, 200 crowded 40-signal slots | 75.35 ms | 79.00 ms | +4.84% | +7.0% |
| host, 300 sparse WAV slots | 25.839 ms | 28.743 ms | +11.24% | +16.0% |
| host one pass, crowded | 16.50 ms | 16.60 ms | +0.61% | +2.0% |
| small, crowded | 10.10 ms | 10.10 ms | +0.0% | +1.0% |
| small, sparse | 12.527 ms | 12.490 ms | −0.30% | +1.0% |
| marginal, pooled crowded+wide+fading | B pass 3: 15.535 ms per new decode | 8.935 ms per new decode | – | ≤ B |

C1 passes on `main`. On the sparse slots, by stage: the multi-symbol
attempt +2.33 ms, order 2 +0.70 ms, OSD-1 −0.13 ms (reported).
Cortex-M33 (emulated, the seven slots): small instructions per slot
×1.0001 (worst slot ×1.0001), small flash +48 B, host flash −264 B,
static RAM equal, the largest frame change `decode_a_slot` +40 B, no
FMA, `check.sh --stack` passes; deepest measured stack 5 600 → 5 680 B
(reported). AArch64 records and outputs equal x86-64's for B and C (9
bench records, 800 WAV slots × 4 modes), and the tests pass on the A76.
Every acceptance name re-checked unused on both test machines on
2026-11-14.

**The two off-air sessions**, recorded by the maintainer before the
freeze on 2026-11-12 and 2026-11-14 (20 m, 81 slots each, none clipped;
162 slots and 3 287 depth-3 reference decodes together), are stored
apart from the development recordings as
the 2026-11-12 session (TS-570D, 20 m) and the 2026-11-14 session (TS-570D, 20 m),
each with a manifest of every file's SHA-256 (the WAV slots, the 48 kHz
originals, `slots.jsonl`, `session.json`, and `reference.jsonl`, the
reference decoder's depth-2 and depth-3 output):

| Session | Reference, depth 2 / depth 3 | Manifest SHA-256 | `reference.jsonl` SHA-256 |
|---|---|---|---|
| 2026-11-12 | 1 721 / 1 773 | 3d0b12dd7c1ab179c7ca831f86fcb525bed909d8a5f06d8f242923b20abc7eee | 5d97aa7cd9de507430622db81a2591e7fe5ad42173f890f09dc1b944451a1ccb |
| 2026-11-14 | 1 477 / 1 514 | a455cbc1e19b68d244127c267552cb1867dec70c29939e7b12122f1bf2615718 | ea332ca0b3ec8b7c60a18c008a6bd9761e838d24fd17b4173d014ae8cd02763e |

No build of this decoder has read either session.

### Acceptance data (reserved 2026-11-11)

Fresh, generated after the freeze, never seen by this decoder before
C's run. N1 reserved `snsa2` and seed 102 as spares, used only under a
new plan; this is that plan, and no spare is reserved for N2 (a voided
set needs a new plan).

- Bench gain block **`snsa2`**: the same sets and slot counts as
  `snsa1`.
- Empty blocks **`snsa2e0001`–`snsa2e3000`** (6.9 M slots).
- Corpus seed **102**: `sweep`, `dt`, `freq` and `crowded`, as seed 101
  was.
- **`spread-a2`**: the grid of `spread-a1` (fdop 0.5/1/2 Hz × −18/−16/
  −14 dB × 100, 900), seed `spread-a2`; **`spread-a2x`**, fdop 0.2 and
  3 Hz at −16 dB × 100 (reported); **`spreadlow-a2`**, fdop 1 and 2 Hz ×
  −26 and −24 dB × 500 (2 000; for false decodes). Made, hashed and run
  through the reference decoder exactly as N1's spread sets were.
- **Two off-air sessions** of 20 minutes each, recorded by the
  maintainer on different days before the freeze (at least 160 slots
  and 600 reference decodes together), each in a new directory outside
  the off-air folder the corpus tools walk, hashed at once, the
  reference decoder run once at depth 2 and 3 with its outputs hashed
  and committed; no build of this decoder reads them before C's run.
- The 800 WAV slots with the generator's transmitted messages.
- The corpus's seed-2 sets are not used. `spread-a1`, `spread-a1x`,
  `spreadlow-a1` and the seed-101 sets are development data now: run
  and reported (host and small); `spread-a1` is also judged by N1's
  standing rule (R1), which claims no gain there.

Configurations `host`, `host,passes=1`, `small`; B and C. Recorded as
in N1, plus the new attempt's and OSD-2's runs and decodes per slot. The
bench records carry them as `msd_attempts` and `osd2_runs` and, per
decode, `msd` and `osd2` (each written only when set); the empty-slot
counts for F2 and for the freeze's bound are made in tree with
`paired_bench osdlater` and `osdlater sum`, which count N1's and N2's
stages together as the development count did.

### Acceptance data as generated (2026-11-14)

Generated after the freeze, before any run of B or C on it, as N1's
was: `spread-a2` (900 slots, seed `spread-a2`), its reported points
(fdop 0.2 and 3 Hz at −16 dB, 200 slots, seed `spread-a2x`),
`spreadlow-a2` (2 000 slots, seed `spreadlow-a2`) and the corpus
seed-102 sets (`sweep` 1 050, `dt` 210, `freq` 150, `crowded` 80), none
clipped; every file hashed, then the reference decoder (WSJT-X
3.0.0-rc1 `jt9`) run at depth 3 and 2 on the spread sets. One manifest
of every set's and every reference output's SHA-256 has SHA-256
bd33edef9673072f62f7a7f2e7d87064e1de87acdafe3eb49b80c463e13bdc1f. The
files' write protection is not enforced by their file system, so these
hashes are checked before and after every run; a mismatch voids the
set.

The reference decoder's first invocation produced no decodes: it passed
each set's path relative to a directory other than the one `jt9` ran
in, so every call named a file that did not exist there, and `jt9` read
no audio and printed nothing (0 of 900, 0 of 200, 0 of 2 000). That
output was discarded, read by no build of this decoder. The reference
output recorded here and in the manifest is the second invocation, with
absolute paths, run once at each depth.

The reference, decoded of sent (depth 3 / depth 2): `spread-a2` 806 /
783 of 900, `spread-a2x` 186 / 185 of 200, `spreadlow-a2` 0 / 0 of
2 000. By point on the main grid, depth 3 (J) / depth 2, 100 each:

| fdop | −18 dB | −16 dB | −14 dB |
|---|---|---|---|
| 0.5 Hz | 78 / 71 | 98 / 94 | 100 / 100 |
| 1 Hz | 79 / 73 | 100 / 98 | 99 / 99 |
| 2 Hz | 55 / 53 | 98 / 97 | 99 / 98 |

and at −16 dB, 0.2 Hz 98 / 98, 3 Hz 88 / 87. Messages the reference
printed that were not sent: `spread-a2` 5 / 3, `spreadlow-a2` 11 / 0,
`spread-a2x` 0 / 0. J = 806 is scored as N1's was: three correct
decodes the reference printed with a trailing "?" marker (one at each
fdop, −18 dB) count as misses; counting them would give 809. Fixed
before C is run: G2 uses J = 806.

### Criteria (C against B; applied mechanically)

| ID | Criterion | Pass if |
|---|---|---|
| F1 | No new false decodes on signal data | 0 in every set, pass and configuration; judged against the generator's transmitted messages where the set has them (every synthetic set, `spreadlow-a2` and the 800 WAV slots) and against the reference's depth-2 and depth-3 output otherwise |
| F2 | Empty slots | host: total U95(F) × n_c / C_a ≤ 1 × 10⁻⁵ on `snsa2e0001–3000`, F every false decode C makes there (N1's and N2's stages together), C_a the OSD runs counted there, n_c the OSD runs per slot of C on `snsa2` `crowded`, measured again |
| O1 | Off-air | each of host and host one pass, pooled over the two new sessions, against the reference's depth-3 list: lost − gained ≤ 0; no new decode outside the reference's depth-2 and depth-3 output |
| R1 | Standing spread set | N1's rule on the `spread-a1` main grid, host and small: lost − gained ≤ 2·√(lost + gained), and K not lower than B's by more than 0.03 |
| G1 | Spread gain | `spread-a2` main grid, host: gained − lost ≥ ⌈0.5 × 32/360 × 900⌉ = 40; at each fdop gained ≥ lost |
| G2 | Against the reference | K on the `spread-a2` main grid ≥ 0.211 (0.5 × K_dev) |
| G3 | Bench gain | pooled `snsa2` crowded+wide+fading new decodes per slot (host, three passes) ≥ 0.2835, and at or below −17 dB ≥ 0.1115 (0.5 × development) |
| S1 | Small | `small` outputs byte-identical to B's on every set; Cortex-M33 small image: flash ≤ B's + 128 B, no frame above B's + 64 B, emulated instructions per slot on the pinned inputs ≤ 1.01 × B's, static RAM ≤ B's, no FMA, no `f64` helper, `check.sh --stack` passes |
| L1 | Losses | per configuration, lost on crowded+wide+fading ≤ 3; `masked`, `edges` ≤ 2 each |
| L2 | Clean sets | as N1: `sweep` and corpus sweep 50% points not worse by more than 0.05 dB; corpus crowded, dt, freq lost ≤ 2 each |
| L3 | Per bin | as N1: each 2 dB bin over crowded+wide+fading+masked, and each fdop of `spread-a2`: b − c ≤ 3·√(b + c) |
| L4 | Level sets | quiet2+quiet4 lost ≤ 3 and lost − gained ≤ 2; `loud`, `raw`: F1 and no panic, the rest reported |
| T1 | Bench tool | as N1: `paired_bench compare B C --partial --gain` PASS on every bench set except `loud` and `raw`, its paired CRC-failure test reported, not judged |
| W1 | 800 WAV slots | no slot loses a decode B has (each configuration, plain); every gained decode among the generator's transmitted messages (F1) |
| C1 | A76 CPU | as N1 (`slotcost`, aligned builds, rounds B C then C B, the mean of both; rows as N1's freeze record defined them): host three passes ≤ +7.0% crowded and ≤ +16.0% sparse; host one pass ≤ +2.0% crowded; small ≤ +1.0% crowded and sparse; (C − B ms per slot) ÷ (new decodes per slot) on the pooled gain slots ≤ B's pass-3 ms per new decode |
| M1 | Memory | `peak_bytes` equal to B's in every profile line; maximum resident size ≤ B's + 64 KB (N1's definition) |
| X1 | Determinism | as N1 |
| X2 | First attempt untouched | as N1, except that a pass-1 entry may differ when its payload is the same and its other fields come from a later confirming decode of that payload (item 3) |

N1's G4 and C2 are replaced by S1. PASS if every row passes; otherwise
FAIL. Nothing is reinterpreted and no bound is re-tuned after the data.
Void runs and retries as in N1.

**On PASS:** the maintainer sees the decode change (per set, per SNR
bin, per spread point, off-air, against the reference, with CPU and
memory) before anything merges. Then a fast-forward merge; the docs;
an ADR 0024 amendment (dated): the multi-symbol attempt and its rules,
OSD-2 and its limits, the tier-2 limit 28 and the sync threshold and how
they were chosen, the false-decode budget and the measured rate, and the
acceptance numbers. **On FAIL:** nothing merges; the branch is kept;
the failed rows are recorded as measured; the next step is the
maintainer's. **Incomplete:** as N1.

### Acceptance result (2026-11-16)

Run once, with the binaries and scripts the freeze record pins, on the
data generated after it and the two off-air sessions. As written, the
result is FAIL on four rows; every other row passed.

| Row | Result | Figures |
|---|---|---|
| F2 | PASS | F 30, C_a 68 999 996, n_c 13.94: 8.221 × 10⁻⁶ |
| O1 | FAIL as written | host, pooled: reference 3 287, B 2 440 → C 2 525 (+86, −1); 4 decodes outside the reference's output. One pass: +17, −0, none outside |
| F1 | FAIL as written | the 4 off-air decodes above; one new false decode on `snsa2` `quiet4` (20 signals), host pass 3, through OSD-1 |
| T1 | FAIL as written | `quiet4` host, from the same false decode; every other set and configuration passed |
| X2 | FAIL strictly, PASS leniently | host pass 1: 9 of 73 336 entries differ (7 with a tier-2 decode, 2 other), each with the same payload |
| R1, G1–G3, S1, L1–L4, W1, C1, M1, X1 | PASS | `spread-a2` host +74, −0; K 0.3394 (J = 806); WAVs +130, −0; A76 host +4.89% crowded, +11.05% sparse, one pass +0.61%, small 0.00% / −0.31%, 9.596 ms per new decode against B's 15.884 |

The four off-air decodes are `VA6RR KQ6RT +27` (1 142.5 Hz) and
`W5LST KC9HYY R-08` (1 139.9 Hz) in 215545 of the first session, and
`TJ1GD C6AVD FL15` (527.7 Hz) in 233345 and 233445 of the second. The
reference decoded each of these messages at the same frequency (within
3 Hz) in a nearby slot of the same parity; O1 as written has no rule
for that case.

The maintainer accepted N2 on this result: the four off-air decodes as
real, the one bench false decode as within the empty-slot bound, and
X2 by its lenient reading. N2 was merged by fast-forward.

### Interactions

Each later round re-derives its development bounds on the merged head,
as in N1. N3's a-priori hypotheses run on failed candidates; after N2
that is after the multi-symbol attempt. The early belief propagation
stop must also hold on the new attempt's 30 rounds. N2's cost sits
mostly on sparse slots, where nearly all ten best candidates are noise
and fail every attempt.

### After N2

N3 is planned in "N3: a-priori decoding" below; N4 as in "After N1".
Off-air on development data after N2: 90 of 109 (estimate for N2 was
90–93); development spread set 272 of 316 (86%; estimate 85–90%).

## N3: a-priori decoding (planned 2026-11-12)

The third round of the sensitivity programme. It changes results;
nothing in it has been run on acceptance data. Every number below is on
development data and says so. The development base is N2's frozen
change (adef925); the round's base B is N2's merged tip (see
"Ordering"): 26438c5, whose code is adef925's (the merge added planning
records only).

### Why

After N2 (development data) the host decodes 90 of the reference's 109
on the off-air recording. Of the 19 misses, 6 are decodes the reference
decoder printed with its a-priori marker: it used knowledge of the
message format (CQ in the first field) to decode them. Hints of that
kind are free to a station: whether it is in a QSO and with whom, and
which call pairs it has decoded in the last minutes. QEX §6 describes
a-priori decoding; ADR 0024's provenance table lists it as later, to
be measured for the false decodes it adds. N3 adds it
for the host presets, on candidates every earlier attempt has failed,
with each hypothesis's false-decode rate counted on empty slots.

### What development data showed before the change was fixed

x86-64 unless said, development data only: the bench blocks `main`,
`cap1`, `cap2`; the empty blocks `qv0000`–`qv2999` (6.9 M slots), split
into half A (`qv0000`–`qv1499`, used to choose) and half B
(`qv1500`–`qv2999`, counted only); the corpus's seed-1 sets and its
Watterson set; the off-air recording; the 800 WAV slots; the 360-slot
development spread set. N1's acceptance data is development data and
was not used. Base adef925. Two development prototypes, kept off this
branch; the second one's final form, called P3, is the design fixed
below.

- **Hints are borrowed, the settings travel with them.** In the first
  prototype the settings were in `DecodeConfig`: the small image grew
  56 B of flash and its `decode_a_slot` frame 64 B, with no hints ever
  given. Moved into `DecodeHints`, the small image's flash (102 610 B),
  static RAM (200 772 B) and `decode_a_slot` frame (2 624 B) equal
  adef925's; the host Cortex-M33 image was 12 B smaller (S1 below
  allows that within N2's limits).
- **The acceptance distance is taken over all 174 bits.** A codeword is
  tested against the candidate's hard decisions over every bit: the
  bits the hypothesis does not fix plus the fixed bits where the
  received bits disagree with the hypothesis. Over the unknown bits
  only, a hypothesis is imposed on its fixed bits however strongly the
  signal contradicts them, and noise passes it: at the same limits half
  B gave F = 27 accepted codewords (bound 1.5 × 10⁻⁵ per slot, above
  the whole budget). Over all 174 bits it gave F = 1, then 0 with the
  purity test below. ("After N1" said "over the unknown bits"; this
  replaces it.)
- **Soft bits: the amplitude attempt's only.** Running the hypotheses on
  the first attempt's soft bits as well gave 6–8% more a-priori decodes
  for twice the cost and one more accepted codeword on half B.
- **Rank.** R = 10 (the candidates OSD-1 already runs on); R = 20 for
  every kind gave about 5% more for twice the work, and at rank 19 the
  whole-message kind accepted one wrong ending (73 where a signal
  carried a report; a second candidate of a signal already decoded).
  Rank 20 is kept for the two-call kind only: on the bench +48, +45, +55
  decodes (`main`, `cap1`, `cap2`), none lost, none false; on all 6.9 M
  empty slots at ranks 10–19 (nothing chosen on them) 0 accepted
  codewords, the nearest at distance 48 and 50.
- **Pairs.** The 2 pairs of the list whose fixed bits agree best with
  the soft bits are tried; 4 gave nothing more.
- **Agreement prefilter.** A partial hypothesis is tried only if its
  fixed bits' agreement with the soft bits, Σ s·llr ÷ Σ |llr| over the
  fixed bits (s the hypothesis's sign), reaches the kind's minimum. It
  cuts the work about 5×; without it the cost was +30% instructions
  (+60% on sparse slots).
- **Carriers.** Every accepted pair codeword at distance ≤ 44 and every
  cq one at ≤ 31 on half A and half B was on a steady carrier
  (carrier, strong-carrier and clipped empty slots), tone purity
  0.85–1.0: CQ-like payloads have long runs of zero bits and hold one
  tone for many symbols, which a carrier matches. The cq events left
  (distance 32–40) were on plain noise, sync score ≤ 3 636 (median
  2 955, p99 3 594, largest 3 963 over every event); 93% of true cq
  a-priori decodes on the bench score ≥ 3 700.
- **Hint models** (fixed below) make the gains: under H (party to a
  QSO) most new decodes are of the two-call kind; under M (monitoring)
  about half as many. The sweep and spread gains under H are an "own
  QSO" case: the slot's one signal is the simulated partner.

**Chosen after seeing development data** (disclosed; the acceptance
data is the first fresh test of each):
- R = 10, the amplitude soft bits, the top 2 pairs, and the agreement
  minimum 0.4: on bench `main`.
- Every distance limit and the pair kind's agreement minimum 0.7: on
  half A.
- The whole-message kind's 4-bit margin over the two-call search: added
  after bench `sweep` showed 5 wrong RR73/73 decodes on signals that
  carried reports or locators.
- The purity limit 0.5 and the sync-score floor 3 700 (cq and own): on
  half A.
- The cq limit 37: aimed at the off-air recording's three a-priori CQ
  decodes of the reference (all three recovered at 37, none at 26);
  half A's nearest cq event after the purity and score tests is at 41.
- The two-call kind's rank 20: after the whole-message error at rank
  19 on the bench; its empty-slot count (both halves) was made after
  the choice.

### The change (fixed)

Host presets only (host three passes and host one pass). Everything N2
does is unchanged up to the point where it gives up on a candidate.

1. **Where it runs.** On a candidate that every earlier attempt failed
   (N1's two, N2's multi-symbol attempt where it ran), when the caller
   gives hints with settings: rank below **10** in its pass (the
   two-call kind: below **20**); tone purity — the share of the 58 data
   symbols whose hard-decided tone is the most common one — at most
   **0.5**, else no kind is tried.
2. **Soft bits.** The tone-amplitude soft bits of N1's second attempt
   (taken again where a later attempt overwrote them, or where the
   candidate had none: ranks 10–19). A hypothesis sets its fixed bits'
   soft values to ±**3** × the mean magnitude of the soft bits; then
   belief propagation for **30** rounds; on failure OSD-1 on the same
   soft bits. A result counts only if it keeps every fixed bit, passes
   the CRC, unpacks without hashed calls, and its codeword lies within
   the kind's distance of the hard decisions over **all 174 bits**.
3. **Kinds,** tried in this order; the first acceptance wins. A standard
   message (`i3` 1) is `c28 r1 c28 r1 R1 g15 i3`; the fixed bits are
   `c28 r1` per fixed call and `i3`.

   | Kind | Hypothesis | Fixed bits | Agreement minimum | Distance limit | Also |
   |---|---|---|---|---|---|
   | qso | own call, other call | 61 | 0.4 | 46 | rank < 20 |
   | full | own other `RRR` / `RR73` / `73` | 77 | – | 44 | its codeword's distance must be more than 4 bits below the qso search's best codeword with another payload |
   | pair | a pair of the caller's list (first field may be CQ), the best 2 by agreement | 61 | 0.7 | 44 | – |
   | own | own call in the first field | 32 | 0.4 | 36 | sync score ≥ 3 700 |
   | cq | CQ in the first field | 32 | 0.4 | 37 | sync score ≥ 3 700 |

   The whole-message kind needs no search: its three codewords are
   computed and their distances tested.
4. **Not subtracted until confirmed.** An a-priori decode is listed and
   not subtracted before the next pass. N1's rule for tier-2 decodes
   covers it: a later decode of the same payload that relies on neither
   tier 2 nor a hypothesis takes the entry's place and is subtracted.
5. **API.** The settings are carried with the hints, not in
   `DecodeConfig`, so a decoder never given hints carries none of it:
   ```rust
   pub struct DecodeHints<'h> {
       pub kinds: u8,                 // bit kind − 1 per enabled kind
       pub own: Option<u32>,          // c28 of a standard call
       pub other: Option<u32>,
       pub pairs: &'h [[u32; 2]],     // [first field, second field]
       pub config: Option<ApConfig>,  // None: no a-priori decoding
   }
   impl DecodeHints<'_> { pub fn call(text: &str) -> Option<u32> }
   ApConfig::HOST                     // the values above
   Decoder::decode_passes_hinted(audio, skip, scratch, list, Option<&DecodeHints>, event)
   Decode::apriori() -> u8            // kind used, 0 for none
   ```
   `no_std`, no heap: the pair list is in the caller's storage. The
   decode command takes `--hints FILE` (lines `kinds`, `own`, `other`,
   `pair A B`) and prints the kind of an a-priori decode. Measurement
   settings (other soft-bit sets, the unknown-bit distance, subtraction
   on own evidence, a trace field) may stay in `ApConfig` for the bench,
   off in `HOST`. The arithmetic is rule 3's (`f32` `+ − × ÷`, no FMA,
   no `f64`, no square root).
6. **Small and the Cortex-M builds.** `SMALL` is never given hints and
   its outputs are byte-identical to B's. The Cortex-M33 `small` image
   keeps B's flash, static RAM and frames, and its emulated instructions
   per slot equal B's. The entry points that take no hints compile with
   no a-priori code: the hints reach the candidate decode as a type (no
   hints, or the caller's), the passes reach it through the same wrapper
   as in B, and the counting entry point is generic, so the small image's
   `Decoder::pass` and slot decode are B's machine code. `Stage::Apriori`
   is listed last, so the other stages keep their index. (P3 ran 0.022%
   fewer instructions there: its hints were a run-time argument of the
   pass, which changed how the compiler laid out the unhinted pass; the
   stage's position was not the cause.) The host image may move by code
   layout alone (−12 B of flash, −0.003% emulated instructions on the
   pinned slots without hints, from register allocation in functions the
   change does not touch) within N2's S1 limits.

### Hint models for acceptance (fixed now)

The gains depend on the hints, so the hints are fixed before any
acceptance data exists, by this text and by the bench code at C's SHA.
Each slot's hints are drawn from its transmitted messages with a
generator seeded by the slot's set name and index, so a new set's
hints are new.

- **H, party to one QSO in the slot.** All five kinds. own and other:
  the two calls of one of the slot's non-CQ messages, chosen uniformly
  (own the first field, other the second); a slot with none gets two
  random plain calls (own never CQ). Pair list: each transmitted
  message's pair (both orders for two calls; (CQ, call) for a CQ) is in
  the list with chance **0.65** (measured on the off-air recording: 65%
  of decodes had their pair among the previous minute's decodes),
  filled to **64** entries with random pairs of plain calls from the
  bench's message generator, then shuffled.
- **M, monitoring only.** Kinds pair and cq; no own or other call; the
  pair list as in H.
- **Off-air, causal.** Kinds pair and cq (the sessions are receive
  only, so no own call). The session is decoded slot by slot in time
  order; a slot's list is built from the same run's decodes (same
  binary, same configuration) of the previous **8** slots: (A, B) and
  (B, A) for a decoded "A B …", (CQ, A) and (CQ, B) as well, and (CQ, X)
  for "CQ X …"; plain standard calls only; distinct, most recent first,
  at most **256** entries (the development recording never exceeded
  about 60).

Criteria on gains are judged separately under H and M. M is the
conservative claim and the one the ADR states first; H is the party
scenario and is reported with it.

### Development results of the fixed change (x86-64)

P3 implements the fixed change; its decodes are what C must reproduce
at the freeze. B here is adef925. P2 is P3 without rank 20 for the
two-call kind; P1 is the first prototype (cq limit 26, pair 40, no
purity or score test). Every figure below is P3's unless it names P2
or P1.

| Data | B | H | M | Reference (depth 3) |
|---|---|---|---|---|
| off-air recording (of the reference's 109), causal hints, host / one pass | 90 / 87 | – | 96 / 93 (one pass: P2) | 109 |
| development spread set (360), host | 272 | 352 (+80) | 322 (+50) | 316 |
| corpus Watterson set (180) | 92 | 143 (+51) | 117 (P1) | 119 |
| corpus seed 1: crowded (2 000), sweep (1 050), dt (210), freq (150) | 1 817, 537, 210, 150 | 1 858, 603, 210, 150 | – | – |
| 800 WAV slots, host / one pass | 10 892 / 7 814 | +46 / +25 | +45 / +16 | – |

Every row: 0 lost and 0 false against the transmitted messages. The
causal off-air hints are pair and cq, the kinds of M. Off-air, the
host's six new decodes are all in the reference's list, three of them
its a-priori CQ decodes; one more decode is outside the reference's
output: a CQ the reference decoded in the two previous slots of the
same parity at the same frequency (within 1 Hz).

Bench, gained (`main` / `cap1` / `cap2`; 0 lost and 0 false in every
set, configuration and model; `raw` and the empty bench sets decode
nothing in either):

| Set | H, three passes | M, three passes | H, one pass | M, one pass |
|---|---|---|---|---|
| crowded | +38 / +43 / +38 | +35 / +42 / +36 | +22 / +28 / +13 | +10 / +11 / +5 |
| wide | +439 / +474 / +459 | +426 / +455 / +434 | +47 / +36 / +46 | +23 / +18 / +21 |
| fading | +266 / +242 / +268 | +252 / +231 / +258 | +64 / +36 / +65 | +34 / +14 / +45 |
| masked | +126 / +124 / +103 | +84 / +86 / +71 | +110 / +103 / +100 | +52 / +45 / +44 |
| sweep | +2 530 / +2 549 / +2 525 | +1 242 / +1 293 / +1 238 | +2 530 / +2 549 / +2 525 | +1 242 / +1 293 / +1 238 |
| edges | +6 / +9 / +10 | +4 / +7 / +9 | +6 / +9 / +10 | +4 / +7 / +9 |
| quiet2 | +35 / +37 / +39 | +31 / +36 / +37 | +23 / +25 / +13 | +11 / +9 / +5 |
| quiet4 | +36 / +38 / +35 | +32 / +37 / +34 | +23 / +25 / +12 | +11 / +10 / +4 |
| loud | +40 / +40 / +39 | +36 / +39 / +37 | +24 / +28 / +12 | +11 / +14 / +4 |
| **total** | +3 516 / +3 556 / +3 516 | +2 142 / +2 226 / +2 154 | +2 849 / +2 839 / +2 796 | +1 398 / +1 421 / +1 375 |

New decodes a slot, host three passes (`main` / `cap1` / `cap2`):

| Row | H | M |
|---|---|---|
| pooled crowded+wide+fading (2 000 slots) | 0.3715 / 0.3795 / 0.3825 | 0.3565 / 0.3640 / 0.3640 |
| the same, transmitted SNR at or below −17 dB | 0.1975 / 0.2165 / 0.2060 | 0.1915 / 0.2075 / 0.1955 |
| `fading` (600 slots) | 0.4433 / 0.4033 / 0.4467 | 0.4200 / 0.3850 / 0.4300 |

Host one pass, pooled crowded+wide+fading: H 0.0665 / 0.0500 / 0.0620,
M 0.0335 / 0.0215 / 0.0355; most of the three-pass gain comes in the
later passes. By kind over the three blocks (P2, H): qso 6 365, pair
3 075, full 855, cq 144, own 0 (own is subsumed by qso when the other
call is known). Under H and M, host and one pass: L1's sets lost 0;
per 2 dB bin b = 0 everywhere (the worst b − c − 3·√(b + c) is −6.2);
quiet2 and quiet4 lost 0; corpus seed-1 crowded, dt, freq lost 0 (H).
`paired_bench compare B C --partial --gain` under H passes on every
set of the three blocks, `loud` and `raw` included, its paired
CRC-failure test equal on every set. `small`: byte-identical on
`main`, `cap1`, `cap2` and the WAV slots.

Empty slots, per-kind counted (P2's rules for ranks below 10, which
P3 keeps; the two-call kind at ranks 10–19 counted on its own). Each
slot its own hints: a random own and other call (own never CQ) and 64
random pairs. U95 is the exact one-sided Poisson bound, n the
population's candidates per slot on the bench's `crowded` blocks
(`main`, `cap1`, `cap2`, 1 800 slots; the same under every hint model,
since an a-priori decode runs only after failure and is not subtracted
on its own evidence), M those counted on the empty slots:

| Population | Slots | n (measured; used) | M | F (by kind) | U95(F) × n / M |
|---|---|---|---|---|---|
| all kinds, rank < 10 | half B, 3.45 M | 13.25; 13.7956 (the OSD runs a slot, larger) | 34.5 M | 0 (each kind 0) | 1.198 × 10⁻⁶ |
| qso, ranks 10–19 | both halves, 6.9 M | 23.54; 23.62 (an earlier count, larger) | 69.0 M | 0 | 1.025 × 10⁻⁶ |
| **N3** | | | | | **2.22 × 10⁻⁶** |

With the measured n the bounds are 1.151 × 10⁻⁶ and 1.022 × 10⁻⁶
(2.17 × 10⁻⁶). With N2's development bound (6.748 × 10⁻⁶): **8.97 ×
10⁻⁶** per slot, within the budget of 1 × 10⁻⁵. With 256-entry pair
lists at P3's limits on `qv0000`–`qv0199` (460 000 slots, M = 4.60 M):
0 accepted by any kind (the nearest: full 52, qso 56, pair 54; none
for own or cq), a bound of 8.98 × 10⁻⁶ that is too loose to judge by,
so F2's 256-entry count on 6.9 M slots is the first useful one. On
signal data a 256-entry list changed bench `main` under M by −4 of
1 968 (P1).

Cost. Cortex-A76 (aligned builds, rounds B C then C B, every run
valid), under H: host three passes on the 200 crowded 40-signal slots
79.1 → 79.6 ms (+0.6%); host on the 300 sparse WAV slots 28.77 →
29.15 ms (+0.38 ms, +1.3%); host one pass 16.6 → 16.6 ms; small
crowded 10.1 → 10.1 ms, small sparse 12.52 → 12.53 ms (+0.07%). About
2.6 ms per new decode on the crowded slots (0.45 ms ÷ 0.17 new decodes
a slot, the count from P2's run; P3 adds none on `crowded`), against
15.5 ms per new decode of B's pass 3. x86-64 user instructions on the
800 WAV slots (P2): +1.15%, sparse +1.45%; P3 +0.36% more. By kind on
sparse slots (P1): pair and cq most of it, the two-call kinds little.

Memory: `peak_bytes` 942 240 for B, for C with no hints and for C
under H (three WAV slots); maximum resident size B 3 936 / 3 932 KB, C
under H 3 952 / 3 968 KB (+16 / +36 KB); no heap, no new buffers.
About 1.5 KB of stack in the a-priori frame (two copies of the 174
soft bits and the hypotheses) is an estimate: no test measures a
hinted decode's stack yet. `Decoder` within its size test's 232 B.

Cortex-M33 (`check.sh --stack` passes): the small image's flash
(102 610 B), static RAM (200 772 B) and every frame (`decode_a_slot`
2 624 B) equal B's; the host image 115 222 B against 115 234 B
(−12 B), static RAM equal; no FMA and no `f64` helper in either.
Emulated on the seven pinned WAV slots, the small image runs 25 000–
32 000 fewer instructions a slot (875 852 063 against 876 048 236 in
all, −0.022%) with the same decodes and the same stack high-water mark
(5 680 B): the staged event code in `Decoder::pass` changed with the
new stage, and the small image's text is 40 B smaller there.

### Development results re-measured on N2's merged tip (2026-11-22)

C is the port of P3 to N2's merged tip (B = 26438c5, whose code is
adef925's), with one change of code layout only (S1 in "The change",
item 6). Every figure was measured again with P3's tools, data and
settings; nothing was re-chosen.

- **Bench, sets and WAV slots: equal to P3's.** Every bench figure
  above (by set, block, model, three passes and one pass), G_dev, F_dev,
  the −17 dB rows, L1–L4, the per-bin test, T1 (`compare --partial
  --gain` PASS on 11 of 11 sets of each block), the spread set (H 352,
  M 322), the Watterson set (143), corpus seed 1 (crowded 1 858, sweep
  603, dt 210, freq 150) and the 800 WAV slots (H +46 / +25, M +45 / +16)
  reproduce P3's numbers exactly; 0 lost and 0 false throughout. With
  no hints, C's host records equal B's on `main`, `cap1` and `cap2`
  (24 500 slots each), and its host and `small` outputs on the WAV slots
  equal B's; `small` records equal B's on the three blocks.
- **n and the empty-slot counts: equal to P3's.** n on the bench's
  `crowded` blocks 13.25 (rank below 10) and 23.54 (two-call kind, ranks
  10–19). Rank below 10, half B, every kind counted at P3's limits and
  tests from one run: M 34 499 990, F 0 (nearest within the other tests:
  full 51, qso 48, pair 48; no own or cq event passes the score and
  purity tests). Two-call kind at ranks 10–19, both halves: M 69.0 M,
  F 0 (nearest 48). 256-entry lists on `qv0000`–`qv0199`: F 0 (nearest
  full 52, qso 56, pair 54).
- **Joint bound:** N1's and N2's stages F 30 (w 13.94 ÷ 68 999 996),
  N3's two populations F 0 and F 0: **8.51 × 10⁻⁶** with the n used
  above (8.48 × 10⁻⁶ with the measured n); N1 and N2 alone 8.22 × 10⁻⁶.
  The separate-bound sum, not judged, is 1.044 × 10⁻⁵.
- **Off-air, on the sessions that are now development data** (N2's
  two sessions and a quiet-band recording of 2026-11-18; causal
  hints; reference depth 3): host three passes 2 604 → 2 685 of 3 388
  (+81, −0; per session +38, +36, +7), one pass 2 073 → 2 093 (+20, −0).
  Ten new decodes outside the reference's depth-2 and depth-3 output
  (nine in the first session, one in the quiet one, none in the second;
  none in one pass), every one an a-priori `pair` decode: the
  maintainer's rule confirms all ten, the identical-message rule nine.
  B's own outside decodes (not judged): 17 in host three passes, 12
  confirmed by the maintainer's rule. The net gain is 0.024 of the
  reference's count, as on the first development recording (O1's gain
  bound, ⌈0.012 × J⌉, is unchanged).
- **x86-64 CPU** (paired user + system time, one decode per process, B
  and C alternating, 800 WAV slots, C under H): host three passes 32.16
  → 32.62 ms (+0.46 ms, +1.42%; sparse +1.90%, the rest +1.29%); host one
  pass +1.52%; `small` +0.01%. The Cortex-A76 rows were not re-measured.
- **Memory:** `peak_bytes` 942 240 for B, for C with no hints and for C
  under H; maximum resident size equal within 0.3 MB of process noise.
  Cortex-M33 host image emulated with each pinned slot's development
  hints: stack high-water 13 268 B against 13 204 B without hints
  (+64 B); with every kind and hypothesis tried (limits 255) also
  13 268 B. The a-priori stage's own deepest point is 7 500 B, below the
  multi-symbol attempt's; `apriori_decode`'s frame is 1 680 B.
- **Cortex-M33** (`check.sh --stack` passes): the `small` image's flash
  (102 610 B), static RAM (200 772 B) and every frame equal B's; its
  emulated instructions on the seven pinned slots equal B's
  (876 049 423 in all, the same decodes, stack high-water 5 680 B). The
  host image 115 222 B against 115 234 B, static RAM and frames equal,
  emulated instructions without hints −0.003%. No FMA and no `f64`
  helper in either.

### Amendment: the whole-message kind's rival check (2026-11-22)

Run once on N2's acceptance data (development data now, see "Freeze
point"), C made 2 false decodes under H on `snsa2`, both of the
whole-message kind at tested distance 44 (its limit): `OWN OTHER RRR`
on slots that sent the same two calls with `+05` (`masked`) and with a
grid (`sweep`). M made none. The 4-bit margin over the two-call search
did not stop either: that search had not found the transmitted message.
The maintainer chose to tighten the whole-message kind, choose the new
parameter on development data, and then freeze. This amendment is fixed
before any figure of the changed decoder exists.

**The change.** Only the whole-message kind (`full`) changes; the other
kinds, their order and every other setting stay as fixed above.
- **Rival check.** When the whole-message kind's best codeword W (own
  call, other call and `RRR`, `RR73` or `73`) passes its distance limit
  and the 4-bit margin, it is compared with every other message of the
  same two calls: the same `c28 r1 c28 r1` and `i3`, any other `R1 g15`
  that unpacks (grids, `R` grids, reports, `R` reports, the blank third
  field and the other two whole messages; 65 533 payloads, all
  enumerated). The metric is the soft distance from the candidate's
  soft bits (the same amplitude soft bits the kind is tested on),
  D(p) = Σ |llr_i| over the 174 bits where p's codeword differs from
  the hard decisions (the maximum-likelihood order for these messages).
  W is a decode only if min over the rivals of D(p) − D(W) > δ × m, m
  the mean magnitude of the soft bits. The codewords of the same calls
  differ by a linear map of the 16 `R1 g15` bits, so the 65 533 rivals
  are walked in Gray-code order from 16 difference codewords, with no
  table and no heap; the check runs only on a whole message that
  would otherwise be accepted.
- **Parameters.** δ on the grid {0, 1, 2, 3, 4, 5, 6, 8, 10, 12}; the
  whole-message distance limit L on {44, 42, 40, 38, 36}, lowered only if
  no δ on the grid meets the rule at L = 44.
- **Not changed:** M (pair and cq) never runs the whole-message kind,
  so its outputs do not depend on δ or L and must be byte-identical to
  C's before this amendment; the same holds for the causal off-air hints
  (pair and cq), with no hints, and for `small`.

**The rule for choosing them, on development data only.** The data: the
development sets of "What development data showed" (the bench blocks
`main`, `cap1`, `cap2`, the corpus's seed-1 sets and its Watterson set,
the 800 WAV slots, the development spread set; the off-air recording)
and N2's acceptance data, all development data now: the bench block
`snsa2`, corpus seed 102, `spread-a2`, `spread-a2x`, `spreadlow-a2` and
N2's two off-air sessions. N1's acceptance sets are not used. `snsa2`
is used for the choice: the freeze uses fresh acceptance data under
unused names (`snsa3`, `snsa3e*`, seed 103, `spread-a3`, `spread-a3x`,
`spreadlow-a3`, two new off-air sessions) as "Acceptance data"
requires, so a set used to choose is never the one that judges.
- A pair (δ, L) is admissible if it gives 0 false decodes by F1's rule
  on every one of those sets under H and under M, host three passes and
  host one pass.
- Among the admissible pairs at the largest admissible L, δ is the one
  with the largest H gain: the sum over those signal sets of gained −
  lost against B, H, host three passes. Ties go to the larger δ.
- Every grid point at L = 44 is run; a lower L only if none is
  admissible there.
- The empty-slot counts are not used to choose. The check and a lower
  limit only remove whole-message decodes, so the whole-message kind's
  count without the check (as counted, F 0, nearest 51 on half B) bounds
  it; that count, n, M and the joint bound are reported again with the
  choice.

The chosen values and their figures are recorded with the freeze; the
development bounds above are re-derived from C's records with the
chosen values (G_dev, F_dev, S_dev and K_dev under H may change; under
M they cannot).

### Amendment: the fix round after the reviews (2026-11-23)

The reviews of C (477c1d6's code) found two places where the code does
not do what "The change" says, a bench hint seed that does not follow
"Hint models", and work the decisions do not need. This amendment is
fixed before any figure of the changed decoder exists. It chooses no
parameter: every change below is a rule with no value to tune, so no
development set is used to choose anything.

**Changes to decode behaviour** (results may change; development data
only):
1. **No a-priori decoding on a candidate with an erased symbol.** A data
   symbol is erased when its three soft bits are exactly 0: the symbol
   lies outside the audio the decoder was given (a slot cut short, a
   missing start, input skipped as missing, a candidate whose symbols run
   past either end of the slot), or all eight of its tones have the same
   value. Such a candidate is given up as before, with no hypothesis
   tried. Why this and not one distance for every path: the empty-slot
   count is made on full slots, so its candidates have no erased symbol;
   with the rule, every candidate the a-priori stage runs on is of the
   kind the count measures, with no new population. Belief
   propagation's distance leaves out a bit of exactly 0, while OSD-1, the
   fixed bits' disagreements and the whole message's distance decide it
   as 0; over an erased symbol's bits that made a codeword found by
   belief propagation nearer than the same codeword found by OSD-1 (on a
   slot cut at about 13 s, 6 against 17 to 30 bits). Without erased
   symbols the four agree except on a single soft bit of exactly 0 where
   two tones tie, which occurs in full slots and so in the count as it
   runs. The empty-slot counter applies the same rule (it calls the same
   function), so it counts only the candidates the stage runs on: M and n
   are counted again (half B, the two-call kind's ranks 10–19, and n on
   the bench's `crowded` blocks).
2. **Admissible means a plain standard message.** A codeword is a decode
   of a hypothesis only if its payload is a standard message (`i3` 1)
   with neither call hashed, both `/R` bits clear, and not `R` with a
   grid, on every path (belief propagation and OSD-1) and every kind.
   This is "unpacks without hashed calls" of "The change", item 2, as
   the maintainer's outside-decode rule reads it: a hashed call, a `/R`
   call and `R` with a grid never confirm, so an a-priori decode of one
   off-air could only fail O1. It only removes decodes.
3. **The bench's hints are seeded by the slot's set, block and index**,
   as "Hint models" fixes them, and no longer by the transmitted
   payloads alone (two slots that sent the same messages, and every slot
   of a set with nothing sent, had the same hints). The model itself is
   unchanged, except that a message that is not a standard message (free
   text, below) gives no call to the hints. Every bench figure under H
   and M changes with it; the WAV sets' hint files do not.

**Changes that must not change any decision** (shown by records and
outputs byte-identical to those of C with changes 1–3 alone, or, where
those are the subject of the run, by equal decisions):
- The rival check stops as soon as its answer is known: the threshold
  D(W) + δ × m is set before the walk, a rival's sum stops at the first
  bit that takes it past the threshold, and the walk ends at the first
  rival at or under it. The 58 leading payload bits, the same in every
  rival, are summed once. The sums are the same additions in the same
  order as before, so with δ = 0 every decision is the one before. The
  exact least rival distance is kept for measurement only.
- Under M (no own or other call) the stage no longer computes soft bits
  for ranks 10–19, where no kind it enables can run.
- The library's interface changes shape (the hints and the settings are
  separate arguments, the kind is a type, each kind's settings are one
  record, measurement settings are under `profile`), a hinted entry
  point for passes 2 and on is added, and the decode command and the
  bench call the plain entry points when no hints are given.

**A stress set for the whole-message kind** (development data; reported,
not judged). Empty slots cannot measure the confusion the rival check
exists for: the QSO partner sends a message of the two calls that is not
a whole message, and the whole-message kind takes it for one. Set
`partner`: each slot one signal at 200–2 800 Hz, dt −0.3…+0.7 s and an
SNR uniform in −24…−10 dB, two random plain calls A and B, and by slot
index in turn one of seven messages: `A B` with a report (−24…+9 dB), with
`R` and a report, with a grid, `RRR`, `RR73`, `73`, or a free text of the
partner's last over (`TNX 73 GL`, `TU 73 GL`, `73 TNX QSO`, `GL 73`,
`TNX FER QSO`) that carries neither call. Decoded host three passes and
one pass under H (the bench's model: own A and other B where the message
is a standard one, random calls for free text, where any calls are the
QSO's equally), once with the rival check and once without it. A decode
is false if its payload is not the slot's. The development block is
**`ptn1`**, 210 000 slots (30 000 of each message): with 0 false the
one-sided 95% bound is 3.0 ÷ 210 000 = 1.43 × 10⁻⁵ per slot, and 2.5 ×
10⁻⁵ per slot of the four messages that are not whole messages, below
the rate before the check on `snsa2` (2 in 24 500 slots under H). The
acceptance block **`ptn3`** (the same set, 210 000 slots) is made after
the freeze with the other acceptance data and judged by F1 (0 false
decodes under H, host three passes and one pass, with the check).

**What is measured again with the changed decoder**, as "Development
results re-measured" did: every development set and N2's sets under H
and M, host three passes and one pass (gained, lost, false); the causal
off-air hints on N2's two sessions and the quiet-band recording; with no
hints, identity with B (bench, WAV sets, host and `small`); S1 on the
Cortex-M33, with B's images rebuilt at C's build path; M1; the
empty-slot counts and n, and the joint bound; C1 and X1 on the A76; and
the rival check's cost per call and its worst case per slot on x86-64
and the A76, and C1's rows with 256-entry pair lists (reported). A false
decode on any development set by F1's rule, or a joint bound above 1 ×
10⁻⁵, stops the round, and the next step is the maintainer's.

### Implementation

A clean branch from N2's merged tip; the prototypes' history is not
merged. One thing per commit, CI passing on each: `DecodeHints`,
`ApConfig` and the hinted pass calls with no kind enabled (outputs
byte-identical to B's, Cortex-M33 sizes as S1); the hypotheses, the
agreement, the tone purity and the 174-bit distance, with tests; the
a-priori stage and the kinds; the subtraction rule extended to
a-priori decodes; `Decode::apriori()` and the decode command's
`--hints`; the bench's hint models (H, M, causal) and its empty-slot
counter per kind and population; a stack test of a hinted host decode
(M1's bound); `ApConfig::HOST`. Then reviews of the
whole change, a fix round for what they find, and the freeze.

### Ordering

N3's implementation branch starts from N2's merged tip, after N2's
acceptance and merge; nothing of N3 is built on an unaccepted N2. If N2
fails or is not merged, this plan does not start: its development
figures are against N2's change, and the round is planned again on the
head as it then stands. If N2's merged tip decodes differently from
adef925 on the development data, P3's development run is repeated on it
before the freeze (same settings, nothing re-chosen) and the bounds
below are re-derived from that run.

N2 was accepted and merged (26438c5). Its tip's code is adef925's, so
B decodes as the development base did; P3's development run was
nevertheless repeated on it with C ported to it (branch from 26438c5),
the same settings and nothing re-chosen, and the bounds below re-derived
from that run.

### Freeze point

As N2's: one commit that holds C and its tests; shows C's records and
outputs on the development data above equal to P3's (differences
explained as N1's freeze record did); records C's SHA, the SHA-256 of
B's and C's `paired_bench` and `cat-ft8-decode` (x86-64 and AArch64
aligned builds) and of the Cortex-M33 images, the SHA-256 of every
measurement script used, the development bounds (below, from C's own records
under H and M), n re-measured for both populations on C's development
`crowded` records, and the A76 development timing on `main` under C1's
rules. It also records:
- **The budget check** (amended 2026-11-22, see "Budget"). The joint
  bound of N1's and N2's accepted counts and N3's development counts
  (recomputed with the re-measured n) is at most 1 × 10⁻⁵, or the round
  stops with no acceptance data made. The text that follows is the rule
  as first written, kept for the record: N2's accepted false-decode bound (N2's F2 figure
  on `snsa2e0001–3000`), called E_N2, replaces 6.748 × 10⁻⁶ wherever
  this plan uses N2's figure. If E_N2 plus N3's development bound
  (recomputed with the re-measured n) exceeds 1 × 10⁻⁵, the round stops
  with no acceptance data made.
- **Identity.** The Cortex-M33 images meet S1, and `small` and every
  unhinted output equal B's on the development data.
  This is a property of the code, not of data: if it fails, the code is
  fixed before the freeze.
- **The development values above are P3's.** C's records must equal
  them; a difference is explained as N1's freeze record did, and a
  bound changes only if C's own records differ from P3's.
- **N2's acceptance data, now development data.** `snsa2`,
  `snsa2e0001–3000` (both list lengths), corpus seed 102, `spread-a2`,
  `spread-a2x`, `spreadlow-a2` and N2's two off-air sessions are run
  once with C under H, M and causal hints and reported. Nothing in the
  change may be re-chosen on them. If C makes a false decode there by
  F1's rule or O1's rule (the maintainer's, below), or the joint bound
  with those counts exceeds the budget, the round stops with no acceptance data made.
- If C1 fails on `main`, the round stops with no acceptance data made.
- Every acceptance name re-checked unused, on the x86-64 and the
  Cortex-A76 test machines.

**Off-air first.** The two new sessions (below) are recorded after C is
complete and its development records match P3, and before the freeze
commit: recorded by the maintainer, hashed, run through the reference
decoder once at depth 2 and 3, and those hashes committed. N2's
sessions are not N3's acceptance data.

After the freeze, a second commit records the generated acceptance
audio's hashes and the reference decoder's outputs on it. No output of
C on acceptance data exists before both.

Development bounds (P3's, fixed now; C's records must equal them):
G_dev, the worst block's pooled crowded+wide+fading new decodes a slot
(host three passes): H 0.3715, at or below −17 dB 0.1975; M 0.3565, at
or below −17 dB 0.1915 (all `main`). F_dev, the worst block's
`fading` new decodes a slot: H 0.4033, M 0.3850 (both `cap1`). S_dev
on the development spread set, host: H 80/360, M 50/360. K_dev =
S_dev × 360 ÷ (J − B), J − B = 316 − 272 = 44: H 1.818 (reported), M
1.136. L_dev and Q_dev are 0 for every configuration and model.

### Freeze record (2026-12-05)

The maintainer approved the freeze on 2026-12-05. **C** is 20548e8, five commits on 26438c5:
ca6bb18, e169b2f, ada2e0d, d193c6a and 20548e8. **B** is 26438c5 (N2 merged). The plan text
is this commit's parent, 22b79ea, with the two amendments of 2026-11-22 and 2026-11-23. On
C's tip and on each of its commits, rustfmt, clippy (all features, default, and thumbv8m with
no default features) with warnings denied, the tests (release, `profile`, no `std`) and docs
with warnings denied all pass. Rust 1.75 builds the library with B's two warnings.

The acceptance runs use exactly these binaries. The x86-64 builds are aligned as in C1, made
from `git archive` extractions at one path with N2's `Cargo.lock` (bca0b2bc…), rustc 1.93.0.
The AArch64 builds are aligned too, made on the A76 with the same `Cargo.lock`, rustc 1.99.1;
C's AArch64 binaries were built from a tree that differs from C's only in a comment of one
test file. The Cortex-M33 images come from `check.sh` at one extraction path, every file
touched so that nothing is reused from another build.

| Binary | B | C |
|---|---|---|
| x86-64 `cat-ft8-decode` | 1df51fc30b1fa769c45a155e693e151fb5ede677782d1a7fbc4737f0e6d871d3 | d8da039a17d92d01f2d9c5b38ca4a256c2f6c3e5767aa64460437eae57fcbfab |
| x86-64 `paired_bench` | 849aa38ef51632f3be6e381135ed46ba520516a005d487d0ba6fc9aa8e2b2b82 | d531aa7c5b4d53a9d8b6108345be1bc16bfec169faa47adb0fa0ba41d7bf3d68 |
| AArch64 `cat-ft8-decode` | f507496c0eeec1411b009f32fb8d22d1cf019183778603ce529faa988a8e4fdf | b3ca2377d769ccff14d7cd6899623601fa86154a69fa699515caae6c0a57c395 |
| AArch64 `paired_bench` | 68d60f3e6062ad50ab02eb7e5d41caa405aca2fb20699efcd25e0c287febac97 | d3739007bb8329a27fc7efe95bf819d1807becd6b8fa03142bf7ef5ea99d6b47 |
| Cortex-M33 small image | 0df6bb89596ecde1809f8a24ddefd8b32e2238aebe5f00462dece9bcfb40c613 | 5531152fc2f115718452a8ec11aa1135c856d33a7cd4447fcac54697a0f86fd1 |
| Cortex-M33 host image | b3296b8517e437e8c9d243902cfee5bfe127837c4ac61bbd41ad090194e3abd4 | 6f760bd92291bd09b9ee2e57fdcfedc09577941733e83a2e15c6c27cc02d4d53 |

Every measurement script used is pinned by the SHA-256 of a manifest listing each one,
11075a5e0da655955ef45d9fbb518e092ac3d8da47249d1fcb10893b4eeb2ca3. `ft8sim` and `jt9` are the
same files as N1's and N2's.

**The amendments' choices.** The rival check uses δ = 0 at the whole-message limit L = 44,
chosen by the first amendment's rule. Every grid point was admissible, and δ = 0 kept the
largest H gain. The second amendment chose no parameter. **The gain criteria keep P3's fixed
development bounds**, by the maintainer's decision of 2026-11-24:

| Bound | H | M |
|---|---|---|
| G_dev (pooled crowded+wide+fading) | 0.3715 | 0.3565 |
| G_dev at or below −17 dB | 0.1975 | 0.1915 |
| F_dev (`fading`) | 0.4033 | 0.3850 |
| S_dev (spread set) | 80/360 | 50/360 |
| K_dev | 1.818 (reported) | 1.136 |

L_dev and Q_dev are 0. G1–G4 therefore stand as written in "Criteria".

For information only (not used to judge), C's own records give, with the bench hints seeded
by set, block and index as the second amendment fixes them:

| Bound | H | M |
|---|---|---|
| G_dev | 0.3720 | 0.3525 |
| G_dev at or below −17 dB | 0.2035 | 0.1925 |
| F_dev | 0.4000 | 0.3800 |
| S_dev | 80/360 | 50/360 |

**C on the development data (x86-64).** Gained / lost / false against B, judged against the
generator's messages:

| Data | H host | H one pass | M host | M one pass |
|---|---|---|---|---|
| bench `main` | +3 510 / 0 / 0 | +2 800 / 0 / 0 | +2 153 / 0 / 0 | +1 412 / 0 / 0 |
| bench `cap1` | +3 553 / 0 / 0 | +2 798 / 0 / 0 | +2 229 / 0 / 0 | +1 418 / 0 / 0 |
| bench `cap2` | +3 524 / 0 / 0 | +2 806 / 0 / 0 | +2 203 / 0 / 0 | +1 424 / 0 / 0 |
| bench `snsa2` | +3 554 / 0 / 0 | +2 811 / 0 / 0 | +2 207 / 0 / 0 | +1 425 / 0 / 0 |
| 800 WAV slots | +43 | +22 | +42 | +13 |
| development spread set | +80 | +80 | +50 | +50 |
| corpus seed 1 Watterson / crowded / sweep / dt / freq | +51 / +41 / +66 / 0 / 0 | +51 / +3 / +66 / 0 / 0 | +28 / +39 / +30 / 0 / 0 | +28 / +1 / +30 / 0 / 0 |
| seed 102 sweep / dt / freq / crowded | +66 / 0 / 0 / +35 | +66 / 0 / 0 / +5 | +25 / 0 / 0 / +34 | +25 / 0 / 0 / +1 |
| `spread-a2` / `spread-a2x` / `spreadlow-a2` | +207 / +60 / 0 | +207 / +60 / 0 | +136 / +32 / 0 | +136 / +32 / 0 |

Every cell is 0 lost and 0 false. T1 passes on all 11 sets of every block.

**What the second amendment's two rules changed.**
- Among the WAV sets, only the 800 WAV slots changed. They are 12.5 s partial slots, and late
  signals there have erased symbols: H +46 → +43 and M +45 → +42.
- Every other WAV set is byte for byte as before.
- The causal off-air outputs are byte-identical too.

**Identity.**
- **Interface changes.** The interface, the decision-only rival check and no soft bits for
  ranks 10–19 under M change no decision. C's records and outputs equal those of the code with
  the two rules alone on every development set: the bench under H and M, three passes and one
  pass (98 000 slots each), the stress set (four runs of 210 000 slots), every WAV set and the
  off-air sessions.
- **No hints.** With no hints, C's host and `small` records equal B's on `main` and `snsa2`,
  and its outputs equal B's on every development WAV set.
- **AArch64 (X1).** C's AArch64 records and outputs equal its x86-64 ones:
  - bench `main` with no hints, H, M, H one pass and `small`, 24 500 slots each;
  - the 800 WAV slots with no hints, H, M and `small`.

**Stress set `ptn1`** (development; 210 000 slots, H):
- **A-priori false decodes:** 0, with and without the rival check, in three passes and in
  one.
- **Bound:** at 95% that is 1.43 × 10⁻⁵ per slot.
- **Other false decodes:** the set's 4 false decodes are plain decodes, the same 4 B's code
  makes with no hints.
- **Whole-message decodes:** all 3 079 are right.

**Off-air, causal hints** (N2's two sessions and a quiet-band recording of 2026-11-18):
- host three passes: 2 604 → 2 685 of 3 388 (+81, −0);
- one pass: 2 073 → 2 093 (+20, −0);
- ten new decodes fall outside the reference's depth-2 and depth-3 output, all a-priori pair
  decodes. The maintainer's rule confirms all ten; the identical-message rule confirms nine.

**Budget.** C's counter applies the erasure rule, so it counts only the candidates the stage
runs on. n is measured on C's `crowded` records: 9.7706 for every kind at rank below 10, and
17.5194 for the two-call kind at ranks 10–19.

| Blocks | Population | Lists | M | F | Nearest |
|---|---|---|---|---|---|
| `snsa2e0001–3000` | every kind, rank below 10 | 64 or 256 entries | 46 541 620 | 0 | full 51, qso 49 |
| `snsa2e0001–3000` | two-call kind, ranks 10–19 | 64 or 256 entries | 47 215 284 | 0 | 55 |
| half B | every kind, rank below 10 | – | 23 266 943 | 0 | – |
| both halves | two-call kind, ranks 10–19 | – | 47 210 211 | 0 | – |

The joint 95% bound uses N1's and N2's stages (F 30, w 13.94 ÷ 68 999 996):
- with the `snsa2e` counts: **8.46 × 10⁻⁶** at either list length, within 1 × 10⁻⁵;
- with the `qv` counts: 8.54 × 10⁻⁶.

The rival check is not in the counter, so the count bounds it.

**Cost and memory.**

A76 development timing on `main` (C1's rules; rounds B C then C B, every run valid):

| Row | B | C | Change | Bound |
|---|---|---|---|---|
| host, crowded | 79.05 ms | 79.50 ms | +0.57% | +2.0% |
| host, sparse | 28.755 ms | 29.079 ms | +1.13% | +3.0% |
| host one pass, crowded | 16.6 ms | 16.6 ms | +0.00% | +1.0% |
| small, crowded | 10.1 ms | 10.1 ms | +0.00% | +1.0% |
| small, sparse | 12.509 ms | 12.546 ms | +0.30% | +1.0% |
| marginal | B pass 3: 8.02 ms per new decode | 1.21 ms per new decode | – | ≤ B |

C1 passes on `main`. Also measured, and reported only:
- **256-entry lists:** +0.4% against 64-entry lists.
- **Rival check per call on the A76:** at most 0.30 ms to refuse and 4.8 ms to accept; its
  exact form is at most 6.7 ms.
- **Every kind forced at limit 255:** 79.5 → 90.9 ms a slot.

Cortex-M33 (S1; `check.sh --stack` passes):
- **`small` image:** flash (102 610 B), static RAM (200 772 B) and every frame equal B's. Its
  emulated instructions on the seven pinned slots also equal B's: 876 049 423, with the same
  decodes and a 5 680 B stack.
- **Host image:** 12 B smaller, static RAM and frames equal.
- **No FMA**, and no `f64` helper.

M1:
- **No heap allocation.** The counting allocator's test passes, a whole-message decode
  included.
- **x86-64:** a hinted decode's deepest stack is that of a plain decode (0 B extra), with a
  whole-message decode among the slots.
- **Cortex-M33 host image with hints:** stack 13 252 B against 13 204 B (+48 B).

**Acceptance names** re-checked unused on both test machines on 2026-11-25: `snsa3`, `snsa3e*`,
seed 103, `spread-a3`, `spread-a3x`, `spreadlow-a3` and `ptn3`.

**The two new off-air sessions** were recorded by the maintainer on 2026-11-21
and on 2026-11-23 (both TS-570D, 20 m), and are kept apart
from the development recordings. No build of this decoder has read either one. Before C runs
on them:
- the manifest of every file's SHA-256 is committed;
- the reference decoder is run once at depth 2 and 3, and the SHA-256 of its outputs is
  committed.

Both go in the commit that records the generated acceptance data, as "Freeze point" requires
for the generated sets. They are not part of this record. O1 is judged on these two sessions
as written.

**Acceptance procedure.** Every step is as fixed in "Acceptance data", "Criteria" and
"Budget":
1. Generate `snsa3`, `snsa3e0001–3000`, seed 103 (`sweep`, `dt`, `freq`, `crowded`),
   `spread-a3`, `spread-a3x`, `spreadlow-a3` and the stress block `ptn3`.
2. Hash every one, run the reference decoder on the spread sets and the off-air sessions,
   and commit those hashes and outputs before any output of C exists.
3. Run C and B once with the binaries above. The configurations are `host`, `host,passes=1`
   and `small`. The hint models are none, H and M (`small`: none only), and the off-air
   sessions get the causal hints.
4. Count F2 on `snsa3e0001–3000` with 64-entry and 256-entry lists.
5. Judge every row of "Criteria" mechanically, with `ptn3` judged by F1. Nothing is
   re-chosen after the data.

### Acceptance data (reserved 2026-11-12)

Fresh, generated after the freeze, never seen by this decoder before
C's run; checked unused on 2026-11-12 in the repository (every branch)
and on the x86-64 test machine. No spare is reserved; a voided set
needs a new plan.

- Bench gain block **`snsa3`**: the same sets and slot counts as
  `snsa1`.
- Empty blocks **`snsa3e0001`–`snsa3e3000`** (6.9 M slots), counted
  twice with independent per-slot hints: 64-entry pair lists and
  256-entry pair lists (each with a random own and other call, own
  never CQ).
- Corpus seed **103**: `sweep`, `dt`, `freq` and `crowded`, as seed 101
  was.
- **`spread-a3`**: the grid of `spread-a1` (fdop 0.5/1/2 Hz × −18/−16/
  −14 dB × 100, 900), seed `spread-a3`; **`spread-a3x`**, fdop 0.2 and
  3 Hz at −16 dB × 100 (reported); **`spreadlow-a3`**, fdop 1 and 2 Hz ×
  −26 and −24 dB × 500 (2 000; for false decodes). Made, hashed and run
  through the reference decoder exactly as N1's spread sets were, with
  each slot's transmitted message kept.
- **Two off-air sessions** of 20 minutes each, recorded by the
  maintainer on different days with the same radio and audio chain
  (at least 160 slots and 600 reference decodes together, at least one
  of them a busy band with 15 or more reference decodes a slot on
  average); if the two fall short, a third is recorded before the
  freeze, never after C has run on any of them. Each kept apart from
  the development recordings, hashed at once, the
  reference decoder run once at depth 2 and 3 with its outputs hashed
  and committed; no build of this decoder reads them before C's run.
- The 800 WAV slots with the generator's transmitted messages.
- The corpus's seed-2 sets are not used. N1's and N2's acceptance sets
  are development data: run and reported (host and small, no hints, H
  and M); `spread-a1` is also judged by N1's standing rule (R1).

Configurations `host`, `host,passes=1`, `small`; hints none, H and M
(`small`: none only); B (no hints possible) and C. Recorded as in N2,
plus per slot the a-priori stage's runs per kind and per population,
and per decode its kind (`ap`). The empty-slot counts are made in tree
by the bench's counter, which counts each kind and population and N1's
and N2's stages in the same run.

### Acceptance data as generated (2026-12-22)

The maintainer approved the acceptance run on 2026-12-22. The data below was generated that day, after
the freeze and before any run of B or C on it. The sets are:
- `spread-a3` (900 slots, seed `spread-a3`) and its reported points (fdop 0.2 and 3 Hz at −16 dB, 200 slots,
  seed `spread-a3x`);
- `spreadlow-a3` (2 000 slots, seed `spreadlow-a3`);
- the corpus seed-103 sets (`sweep` 1 050, `dt` 210, `freq` 150, `crowded` 80).

None is clipped, and every slot's transmitted message is kept. Every file was hashed, then the reference
decoder was run once at depth 3 and once at depth 2 on the spread sets, with absolute paths. One manifest
of every set's and every reference output's SHA-256 has SHA-256
7e9e3845b8caf79870990b1592ffd05c440a570b8da9ea769f7085b275e48905. The reference outputs' SHA-256:

| Output | Depth 3 | Depth 2 |
|---|---|---|
| `spread-a3` | d3751f328fbf18978704c32a929bf6302e546cad17c58849c77cf7194ffa11e9 | aa9e5bda2ac3e07fabe59f5874739fd940feace7c23b8fbeebcd27d37af3b85d |
| `spread-a3x` | cbc339adc12a902d0c65a4fbeb819af18e6b1451704185ea3d67ea7fcffcd36b | 634a46e94d147aa51e847b3976a3b0320165a53ada88c2cf8a4c57f5b6f6c630 |
| `spreadlow-a3` | 9cb6031fdecce4e75d0e5b7a3bf95b47be4ac61d26387f7c396b7ab70b9d6b76 | 8d5ee7d24d4a9bf0f744b67c274c11f556e82f57d2c901dbe87e7fc279cd6f7a |

The files' write protection is not enforced by their file system, so these hashes are checked before and
after every run. A mismatch voids the set.

The reference decoded these of the sent messages (depth 3 / depth 2): `spread-a3` 792 / 765 of 900,
`spread-a3x` 189 / 185 of 200, `spreadlow-a3` 0 / 0 of 2 000. By point on the main grid, 100 each, depth 3
(J) / depth 2:

| fdop | −18 dB | −16 dB | −14 dB |
|---|---|---|---|
| 0.5 Hz | 82 / 72 | 98 / 95 | 98 / 98 |
| 1 Hz | 73 / 69 | 99 / 97 | 100 / 100 |
| 2 Hz | 45 / 38 | 97 / 96 | 100 / 100 |

At −16 dB the reported points give 0.2 Hz 98 / 97 and 3 Hz 91 / 88. Messages the reference printed that
were not sent: `spread-a3` 4 / 1, `spread-a3x` 3 / 0, `spreadlow-a3` 8 / 0.

J = 792 is scored as N1's and N2's was: one correct decode that the reference printed only with a trailing
"?" marker (fdop 1 Hz, −18 dB) counts as a miss. Counting it would give 793. Fixed before C is run: G2 uses
J = 792.

**The bench blocks** `snsa3`, `snsa3e0001–3000` and `ptn3` are not files. The pinned bench makes them in
the run from their names, as it made N1's and N2's blocks: each slot's seed comes from its set, block and
index, and the noise from `libm`. Every record carries the slot's sample hash. B's and C's records of each
slot must agree on it, and so must C's x86-64 and AArch64 records (X1).

**Correction to the freeze record (2026-12-22).** The freeze record's sentence "`ft8sim` and `jt9` are the
same files as N1's and N2's" is wrong:
- N1 and N2 used WSJT-X 3.0.0-rc1 (Debian package 3.0.0~rc1+repack-2build1):
  - `ft8sim` 5410d34febdd5f7d91f472f0138a18b369fba58e6ee7125e6ca5eddd04829997;
  - `jt9` 2a70c26b7ecab80ed94f925b9cbb5c206b8687e300b642f9b125eb358dfd85e3.
- The test machine's WSJT-X was upgraded to 3.0.2 (Debian package 3.0.2+dfsg-2) on 2026-11-19, before the
  freeze.
- The upstream 3.0.0-rc1 release package holds different files:
  - `ft8sim` 2238ac1b70b5a6478919ae9926587aca5906839f8f3d661f545268c14e86fe59;
  - `jt9` a872f9ccdbb676d27f82a092a85348aaf80f88bb71f0a0071417e1d63d50bdce.

  So N1's and N2's files could not be used again.

By the maintainer's decision of 2026-12-22, every set above was made, and its reference run, with the
installed 3.0.2:
- `ft8sim` 380b4753bf872473655ed596fb2141abb27353ab56e881c25ea8572ab6f854aa;
- `jt9` cbec59cb9d02a7dd413d79bbbb287648767a2fb20d7094f2b69ed49b80685d07.

The two new off-air sessions' `reference.jsonl` is 3.0.2 output too, made by the recorder. G2's bound comes
from the development reference of 3.0.0-rc1 and is not changed.

**The two new off-air sessions** were recorded by the maintainer on 2026-11-21 and 2026-11-23 (20 m, none
clipped), and are kept apart from the development recordings. Each has a manifest of every file's SHA-256:
the WAV slots, the 48 kHz originals, `slots.jsonl`, `session.json`, and `reference.jsonl`, the reference
decoder's depth-2 and depth-3 output. Both verify against their manifests:

| Session | Slots | Reference, depth 2 / depth 3 | Manifest SHA-256 | `reference.jsonl` SHA-256 |
|---|---|---|---|---|
| 2026-11-21 | 79 | 1 080 / 1 135 | 53fab95d72dd81e263b3e8126d621c149fef506df37bdcc4d790ad192fba039d | 7ac47ee93317fc481b575358161583f12b46b23c8883bddd418cb6cb65b99710 |
| 2026-11-23 | 78 | 1 531 / 1 595 | 6c693af33e9fe58dd6fafc5cb72e73bb654b88038f9c4406430eb39f6c8c72e5 | 7e2a2f75904941ec4b1a4cede85d5100d62720c6eeb13549970620277db8b1dc |

Together they hold 2 730 depth-3 reference decodes, and the 2026-11-23 session is a busy band at 20.4 a
slot. They have 157 slots, against the "at least 160" of "Acceptance data". The maintainer waived the
shortfall on 2026-12-22, before any run of C on the sessions.

The 2026-11-21 session's own note says it was recorded for N5, a later round. The freeze assigns it to N3's
acceptance, and no build of N5 has read it. No build of this decoder has read either session.

**Readings fixed before C runs.** Each of these is fixed by the plan's text or by N2's acceptance:
- **Off-air hints.** Each slot's list is built as "Hint models for acceptance" fixes it: distinct, most
  recent first, at most 256 entries. The development script listed the slots oldest first with no limit.
  Its lists are run and reported alongside, not judged.
- **Reference lines.** In O1, "the reference" is read as N2's acceptance read it, in both of N2's readings:
  - every line of `reference.jsonl`;
  - without the lines the reference flags as a-priori decodes.

  Both must pass. A reference line's trailing "?" marker is removed before matching.
- **n_c and n_p.** Each is measured on C's `snsa3` `crowded` records with no hints, and under H and M; the
  largest judges.
- **G3.** "New decodes a slot" is read both as the gained decodes a slot (the development method) and as
  the net (gained − lost); both must pass.
- **X2.** "Every pass-1 entry of B is in C with the same payload" is read as written. An entry whose
  payload is present with other fields that differ passes, and is reported.
- **L3.** Applied to every configuration and hint model.
- **R1.** K's difference is read as N2's acceptance read it: as a share of J, and from N1's base. The
  smaller difference judges.

### Criteria (C against B; applied mechanically)

| ID | Criterion | Pass if |
|---|---|---|
| F1 | No new false decodes on signal data | 0 in every set, pass, configuration and hint model; judged against the generator's transmitted messages where the set has them (every synthetic set, `spreadlow-a3`, the 800 WAV slots), against the reference's depth-2 and depth-3 output otherwise, and off-air by O1's rule |
| F2 | Empty slots | host, on `snsa3e0001–3000`, separately with 64-entry and 256-entry lists: the joint bound ("Budget") over N1's and N2's stages and N3's two populations, all counted in C's run there, ≤ 1 × 10⁻⁵ (N1's and N2's stages as N2's F2 counted them, n_c on `snsa3` `crowded`); F_p the accepted a-priori codewords of population p (all kinds), M_p its candidates counted there, n_p its candidates per slot of C on `snsa3` `crowded`, measured again (the same under every hint model: an a-priori decode runs only after failure and is not subtracted on its own evidence); counts per kind reported, and the former form E_N2 + Σ U95(F_p) × n_p / M_p alongside, not judged |
| O1 | Off-air | causal hints, each of host and host one pass, pooled over the new sessions, against the reference's depth-3 list: lost − gained ≤ 0; gained − lost ≥ ⌈0.012 × J⌉ (J the reference's count); no decode outside the reference's depth-2 and depth-3 output for its slot unless confirmed by the maintainer's rule below (an unconfirmed one fails F1 and O1); the identical-message rule reported alongside, not judged |
| R1 | Standing spread set | N1's rule on the `spread-a1` main grid, host and small, no hints and M: lost − gained ≤ 2·√(lost + gained), and K not lower than B's by more than 0.03 |
| G1 | Spread gain | `spread-a3` main grid, host: H gained − lost ≥ ⌈0.5 × 80/360 × 900⌉ = 100; M gained − lost ≥ ⌈0.5 × 50/360 × 900⌉ = 63; at each fdop gained ≥ lost under each |
| G2 | Against the reference | M: K on the `spread-a3` main grid ≥ 0.568 (0.5 × K_dev,M = 0.5 × 1.136); H reported |
| G3 | Bench gain | `snsa3` pooled crowded+wide+fading new decodes a slot (host three passes), under H ≥ 0.1858 (0.5 × 0.3715) and under M ≥ 0.1783 (0.5 × 0.3565); at or below −17 dB, H ≥ 0.0988 (0.5 × 0.1975) and M ≥ 0.0958 (0.5 × 0.1915) |
| G4 | Fading | `snsa3` `fading` new decodes a slot (host three passes), under H ≥ 0.2017 (0.5 × 0.4033) and under M ≥ 0.1925 (0.5 × 0.3850) |
| S1 | Small and Cortex-M | `small` outputs byte-identical to B's on every set; Cortex-M33 `small` image: flash, static RAM and every frame equal to B's, emulated instructions per slot on the pinned inputs equal to B's; host image: flash ≤ B's + 128 B, no frame above B's + 64 B, static RAM ≤ B's; no FMA, no `f64` helper; `check.sh --stack` passes |
| L1 | Losses | per configuration and hint model (none, H, M), lost on crowded+wide+fading ≤ 3; `masked`, `edges` ≤ 2 each |
| L2 | Clean sets | as N1, with no hints and M: `sweep` and corpus sweep 50% points not worse by more than 0.05 dB; corpus crowded, dt, freq lost ≤ 2 each |
| L3 | Per bin | as N1, under H and M: each 2 dB bin over crowded+wide+fading+masked, and each fdop of `spread-a3`: b − c ≤ 3·√(b + c) |
| L4 | Level sets | under H and M: quiet2+quiet4 lost ≤ 3 and lost − gained ≤ 2; `loud`, `raw`: F1 and no panic, the rest reported |
| T1 | Bench tool | as N1, under H: `paired_bench compare B C --partial --gain` PASS on every bench set except `loud` and `raw`, its paired CRC-failure test reported, not judged |
| W1 | 800 WAV slots | no slot loses a decode B has (each configuration and hint model, plain); every gained decode among the generator's transmitted messages (F1) |
| C1 | A76 CPU | as N1 (`slotcost`, aligned builds, rounds B C then C B, the mean of both; rows as N1's freeze record defined them), C under H: host three passes ≤ +2.0% crowded and ≤ +3.0% sparse; host one pass ≤ +1.0% crowded; small ≤ +1.0% crowded and sparse; (C − B ms per slot) ÷ (new decodes per slot) on the pooled gain slots ≤ B's pass-3 ms per new decode (B being N2's merged tip: N2's pass 3) |
| M1 | Memory | `peak_bytes` equal to B's in every profile line; maximum resident size ≤ B's + 64 KB (N1's definition); no heap allocation in a hinted decode (the counting allocator's test); the deepest stack of a hinted host decode ≤ the unhinted decode's + 2 048 B, checked by a stack test on x86-64 that the implementation adds, and on the Cortex-M33 host image emulated with hints on the pinned slots (development: 13 268 B against 13 204 B, +64 B) |
| X1 | Determinism | as N1, for each hint model: C's A76 records equal C's x86-64 records (timings removed); the pinned decode hashes pass on every CI target |
| X2 | Identity | with no hints, C's outputs and records byte-identical to B's on every set and configuration; with hints, every pass-1 entry of B is in C with the same payload (its other fields may come from a later confirming decode, as N2's X2) |

PASS if every row passes; otherwise FAIL. Nothing is reinterpreted and
no bound is re-tuned after the data. Void runs and retries as in N1.

O1's gain bound is half the one-sided 95% Poisson lower bound of the
development recording's net gain, 2.613 of 109 (0.024 of the
reference's count): one 19-slot recording is a small sample, and band
conditions differ between sessions. F2 replaces the per-kind shares of
the budget that "After N1" proposed: on half B a kind with no event
already bounds at 1.2 × 10⁻⁶, so five shares would not fit in what N2
leaves. The kinds are counted and reported one by one; each population
is judged on all its kinds together.

**Decodes outside the reference, off-air (the maintainer's rule,
2026-11-18, adopted for N3 on 2026-11-22: "callsign decoded, message
within known set").** A new decode of C outside the reference's depth-2
and depth-3 output for its slot is confirmed only if both hold:
- (a) every callsign it contains is a standard call and appears in the
  reference's depth-2 or depth-3 output somewhere in the same session
  (as a word of any decoded message). A hashed call never confirms.
- (b) the message is a standard QSO message of one of these forms:
  `CQ` (with or without a CQ modifier: three digits or one to four
  letters) with a call and a grid; call call grid; call call report;
  call call R+report; call call `RRR`, `RR73` or `73`. A report lies
  within −50 to +50 dB; a grid is four characters (two letters A–R, two
  digits). Free text, telemetry, nonstandard calls (a /R or /P suffix
  included), `R` with a grid, and every other form never confirm.

Otherwise it fails O1 and F1 counts it as a false decode. A confirmed
one is listed and counted as neither gained nor lost; B's own outside
decodes are listed and not judged. The rule confirms only what the
reference's output supports: it cannot catch a false decode that
carries calls the reference heard in a valid form, which an a-priori
decode does by construction where the calls come from the hints, so
the empty-slot count (F2) and F1's synthetic sets bound that case.

The rule this plan first fixed is reported as a second column, not
judged: the reference decoded the identical message (same text) in the
same session, in a slot of the same 15 s parity at most 4 such slots (2
minutes) before or after, at an audio frequency within 10 Hz. It was
written after the development recording's one such decode (a repeated
CQ). It confirms only repeated messages, and a station's next message
in a QSO is not the same text as its last; N2's acceptance failed on
four outside decodes that the maintainer accepted as real.

### Budget (the maintainer's rule from N3 on, 2026-11-18)

The programme's false-decode budget is 1 × 10⁻⁵ per slot in total.
Every stage is counted on the same empty blocks, and the total is
judged by one exact 95% upper bound on the weighted sum of the stages'
counts, which must be at most 1 × 10⁻⁵. With stage p's count F_p and
weight w_p = n_p / M_p (n_p its runs per busy slot, M_p its runs counted
on the empty blocks), Y = Σ w_p F_p, V = Σ w_p² F_p and w_M the largest
weight, the bound is the 95% quantile of the gamma distribution of
shape (Y + w_M)² ÷ (V + w_M²) and scale (V + w_M²) ÷ (Y + w_M) (Fay and
Feuer's bound for weighted sums of Poisson counts). Separate 95% bounds
added charge each zero-event stage its full three-event penalty and are
much more conservative than 95%; under that sum N3 would not fit
(8.221 × 10⁻⁶ + 2.22 × 10⁻⁶ = 1.044 × 10⁻⁵).

With the figures to date: N1's and N2's stages F = 30, w = 13.94 ÷
68 999 996 (N2's acceptance); N3's population at rank below 10 F = 0,
w = 13.7956 ÷ 34.5 M; N3's two-call population at ranks 10–19 F = 0,
w = 23.62 ÷ 69.0 M (N3's development counts). Y = 6.06 × 10⁻⁶ and the
joint bound is **8.51 × 10⁻⁶** (N1 and N2 alone: 8.22 × 10⁻⁶). The rule
was chosen after seeing these figures, and is disclosed as such.

**On PASS:** the maintainer sees the decode change (per set, per SNR
bin, per spread point, per kind, under each hint model, off-air,
against the reference, with CPU and memory) before anything merges.
Then a fast-forward merge; the docs (`DecodeHints`, `ApConfig::HOST`,
`Decode::apriori`, the decode command's `--hints` and its file); an
ADR 0024 amendment (dated): a-priori decoding moves from "later" in the
provenance table to done, the kinds and their limits and how each was
chosen, the purity and sync-score tests, the 174-bit distance, a-priori
decodes not subtracted until confirmed, the false-decode budget per
population with the measured rates and E_N2, the hint models with M's
gains stated as the claim, and the acceptance numbers. **On FAIL:**
nothing merges; the branch is kept; the failed rows are recorded as
measured; the next step is the maintainer's. **Incomplete:** as N1.

### Acceptance result (2026-12-23)

Run once, with the binaries and scripts the freeze record pins, on the
data in "Acceptance data as generated" and the two off-air sessions,
and judged mechanically. As written, the result is **FAIL on three
rows (F1, O1, M1)**; every other row passed.

| Row | Result | Figures |
|---|---|---|
| F1 | FAIL as written | one off-air decode outside reading S of the reference, unconfirmed (below); 0 new false decodes on every synthetic set, `spreadlow-a3`, the 800 WAV slots and the partner set (a-priori decodes there: H full 3 256, qso 17 141, M pair 8 526, all among the transmitted messages) |
| O1 | FAIL as written | host, pooled: reading A J 2 730, B 2 003 → C 2 080 (+77, −0), 12 outside, all confirmed; reading S J 2 670, B 2 003 → C 2 077 (+74, −0), 15 outside, 1 unconfirmed. One pass: +20, −0 under both readings against ⌈0.012 × J⌉ = 33; 4 outside, all confirmed |
| M1 | FAIL as written | x86-64 maximum resident size: host +44 KB, H +44 KB, but host one pass +88 KB and small +88 KB against +64 KB; `peak_bytes` equal on every line; A76 +0 KB everywhere; no heap in a hinted decode; hinted stack +96 B (x86-64 test), +48 B (Cortex-M33 host image, 13 252 B against 13 204 B) |
| F2 | PASS | 64-entry and 256-entry lists alike: N1's and N2's stages F 31, M 68 999 996, n_c 13.705; rank below 10 F 0, M 46 531 006, n_p 9.670; qso ranks 10–19 F 0, M 47 212 379, n_p 17.492; joint 8.557 × 10⁻⁶ (separate sum 1.004 × 10⁻⁵, not judged); every kind 0 |
| R1 | PASS | host and small +0, −0; M +125, −0, K +0.1547 (share of J) / +0.3360 (from N1's base) |
| G1 | PASS | H +200, −0 (≥ 100); M +140, −0 (≥ 63); gained ≥ lost at every fdop |
| G2 | PASS | M: K = 1.0938 (J 792, B 664, C 804; ≥ 0.568); H 1.5625 |
| G3 | PASS | H 0.4250 a slot (≤ −17 dB 0.2325); M 0.4025 (0.2180) |
| G4 | PASS | H 0.5017; M 0.4800 |
| S1 | PASS | `small` identical; Cortex-M33 `small` flash, RAM, frames and instructions per slot (876 049 423) equal; host image flash −12 B; no FMA or `f64` helper; `check.sh --stack` passes |
| L1–L4, T1, W1 | PASS | no losses anywhere; sweep 50% shift 0.000 dB with no hints, −0.706 dB under M; WAVs H +43, M +42, one pass +22 / +13, 0 lost; T1 20 rows |
| C1 | PASS | host crowded +0.82%, sparse +1.33%; one pass +0.00%; small +0.00% / +0.30%; 1.529 ms per new decode against B's 8.150 |
| X1, X2 | PASS | A76 records and WAV outputs equal x86-64's for every model; no hints identical to B; with hints every one of B's pass-1 entries (74 427 bench, 151 588 partner set) in C with the same payload |

Off-air, per session (causal hints, host three passes, reading A):
2026-11-21 J 1 135, B 861 → C 895 (+34, −0), 6 outside, all confirmed;
2026-11-23 J 1 595, B 1 142 → C 1 185 (+43, −0), 6 outside, all
confirmed. One pass: +13, −0 and +7, −0, 2 outside each, confirmed.
Reading S: +33 and +41; the one unconfirmed decode is in the first
session.

**Causes of the failed rows.** The data was complete for every row
(every run finished, none void in the judged set).

- F1 and O1 host, reading S: the decode is `CQ KO6HEB CM87`, slot
  175615 of the 2026-11-21 session, 1 315.6 Hz. The reference decoded
  the same message in that slot at 1 315 Hz, but only as an a-priori
  line (`a1`); it is the only line with that call in the session.
  Reading S removes such lines, so C's decode falls outside it and its
  call appears nowhere else, which rule (a) needs. Under reading A it
  is inside the reference. The check works as fixed; the failure comes
  from reading S, which drops the reference's own a-priori decodes.
- O1 one pass: a real shortfall against the bound as written. The
  decoder gains +20, −0 (0.73% of J); the development recordings'
  one-pass rate predicted about 16 here. The bound ⌈0.012 × J⌉ was
  derived from the development recording's three-pass gain and applied
  to one pass unchanged.
- M1 one pass and `small`, x86-64: a real measured difference from code
  size. C's x86-64 decode binary is 49 688 B larger (835 624 →
  885 312 B), and its extra resident text pages add 44 KB; `peak_bytes`
  is equal on every line, so no buffer or heap changed. B's host three-
  pass runs already use 44 KB more than its one-pass runs, so the same
  growth stays within +64 KB there. On the A76 the difference is 0.

**Disclosed changes during the run.** The off-air hint lists keep only
calls the pinned C binary's own hints parser accepts: the first host
causal run on the second session stopped on 8 slots with "not a plain
standard call" from free-text words, and was void. Every causal run was
then repeated; the runs that had finished reproduced byte for byte. The
variant with the development recording's list-making script is void on
that session and reported only. The partner set exists only in C, so
its base is C with no hints. Two analysis scripts gained a count after
the pin (n_p for F2, the M33 frame list for S1), and S1's frame
comparison now removes the v0 mangling's impl disambiguator, which
differs between B and C for the same 40-byte frame. No bound, binary or
data changed.

FAIL as written: nothing merges; the branch is kept; the next step is
the maintainer's.

The maintainer accepted N3 on this result on 2026-12-23, waiving the
three failed rows:
- F1 and O1, reading S: `CQ KO6HEB CM87` is a message the reference
  decoded in the same slot at the same frequency, as an a-priori line.
- O1, one pass: +20, −0 against 33; the bound came from three-pass
  data, and no decode was lost.
- M1, x86-64 one pass and `small`: +88 KB against +64 KB, from the
  larger binary's code pages; `peak_bytes` equal, A76 +0 KB.

### Interactions

Each later round re-derives its development bounds on the merged head,
as in N1, and runs its sets with no hints and under M. Any round that
changes the soft bits, the candidate ranks or OSD-1 counts the
a-priori populations again before it is used (the limits are tied to
their count). N4's sync on fewer Costas blocks and its normalised scores
change the scores the floor of 3 700 tests, so N4 counts the cq and
own kinds again. A later change to the hint list's source (the caller's
storage of recent decodes) needs no new count while the list stays at
most 256 entries of plain calls.

### After N3

N4 as in "After N1".

## Later (not in this round)

- Contiguous codeword layout and table CRC, as profiled optimisations that
  must leave results identical.
- Field Day and RTTY Roundup (need the section and state/province tables
  in protocol order). They may be recoverable black-box: pack each
  section/state with the oracle and read the index from its payload bits.
- A field-level payload API (bit offsets and widths, the `c28` of one
  call) for a-priori decoding.
- The subtraction's drift estimate needs a sounder method. The phase of
  each group of symbols is known only within ±3.125 Hz, so a drift above
  about 0.6 Hz/s wraps between groups and the present least-squares line
  cannot follow it. An attempt to unwrap the groups before the fit was
  left out: on recorded off-air audio it chose steep lines (1.5 Hz/s or
  more) for about 4% of subtractions and left more of those signals
  behind, while synthetic slots barely showed it. Any new method is
  checked on recorded audio, not only on synthetic signals, and must not
  leave more behind than the present one.
- Widening the second attempt and OSD-1 from the first 10 to the first 20
  candidates of each pass gave more decodes confirmed by the reference
  decoder on the development recordings, for about 10% more CPU (a rough
  figure from parallel runs). To be evaluated on fresh data, with the
  memory and the embedded targets' time, before it changes a preset.
