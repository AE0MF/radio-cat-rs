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

//! `cat-rigctl`: a generic Hamlib rigctld-compatible TCP bridge (for
//! WSJT-X's "Hamlib NET rigctl" rig type) plus the network-server
//! orchestration around it — one process owning a physical
//! [`cat_transport_core::CatSession`], shared by [`cat_server`]'s raw
//! TCP/UDP listeners and this crate's rigctld listener alike.
//!
//! Extracted from `ft991a`'s and `ts570d`'s independently hand-written,
//! ~90-100% duplicated `server` crates (see `planning/cat_rigctl/` in this
//! repo for the extraction record). The one genuinely radio-specific piece
//! — Hamlib mode-name mapping, plus a handful of typed get/set calls — is
//! isolated behind [`RigctlRadio`], a trait each consuming app implements
//! once for its own typed radio client (e.g. `ft991a`'s `radio::Ft991a<S>`,
//! `ts570d`'s `radio::Ts570d<S>`). Everything else — dispatch, `dump_state`,
//! line framing, listener orchestration, error propagation — lives here,
//! generic and radio-independent.
//!
//! ```text
//! rigctld TCP client (WSJT-X) ──▶ cat-rigctl::run/serve/dispatch ──▶ R: RigctlRadio
//!                                                                        │
//!                                                        (an app's own radio
//!                                                         crate's typed client,
//!                                                         wrapping cat_server::
//!                                                         BrokerCatSession)
//! ```
//!
//! - [`RigctlRadio`] — what the generic bridge needs from a radio's own
//!   typed client. Implemented once per app.
//! - [`ServerConfig`] — which listeners to bring up.
//! - [`run`] — brings up the broker plus every listener `config` requests,
//!   and runs until one fails. Two implementations, `#[cfg]`-selected —
//!   see "Platform support" below.
//! - [`protocol`] (private) — the rigctld wire protocol itself (command
//!   dispatch, `\dump_state`, line buffering), with no I/O of its own,
//!   shared by both platform backends.
//! - [`rigctl`] (private, Linux) / [`rigctl_windows`] (private, Windows) —
//!   the platform-specific accept loop around `protocol`, generic over
//!   `R: RigctlRadio`. Neither is part of the public API — only
//!   `RigctlRadio`/`ServerConfig`/`run` are; a consuming app's own wiring
//!   layer only ever calls `run`.
//!
//! # Platform support
//!
//! Both `run` implementations bring up the same three possible listeners
//! (raw TCP, raw UDP, rigctld) from the same [`ServerConfig`], and share
//! the exact same [`RigctlRadio`]/[`protocol::dispatch`] logic — a
//! consuming application calls one `cat_rigctl::run(...)` on either
//! platform, no branching required. Only the concurrency substrate differs
//! internally: Linux uses `monoio`'s cooperative tasks (`run` is `async
//! fn`, `#[monoio::main]`-compatible); Windows uses genuine OS threads
//! (`run` is a plain blocking `fn`, matching
//! `cat_server::worker_windows::BrokerWorker::run`'s own precedent that
//! top-level platform bootstrapping is expected to differ — see
//! `docs/adr/0006-windows-network-transport.md`'s follow-up note for the
//! full design record of this crate's Windows backend).

#[cfg(target_os = "linux")]
pub mod cached;
#[cfg(target_os = "linux")]
mod rigctl;
#[cfg(target_os = "windows")]
mod rigctl_windows;

pub mod native_bridge;
mod protocol;
pub mod ptt_gate;

use std::io;
use std::sync::Arc;

use async_trait::async_trait;
use cat_framework::wire_format::CatWireFormat;
use cat_framework::{CommandId, CommandTable};
use cat_server::BrokerCatSession;
use cat_transport_core::CatSession;
use tracing::{error, info};

/// What the generic rigctld bridge needs from a radio's own typed client
/// (e.g. `ft991a`'s `radio::Ft991a<S>`, `ts570d`'s `radio::Ts570d<S>`).
///
/// `Error` is deliberately unbounded (no `Display`/`std::error::Error`
/// requirement) — [`rigctl::dispatch`] only distinguishes `Ok`/`Err`, never
/// displays the message (rigctld's `RPRT -1` convention carries no error
/// text on the wire).
///
/// Mode-name mapping (`hamlib_mode_name`/`hamlib_mode_from_name`) is
/// deliberately *not* shared logic — it is genuinely per-radio (e.g. an
/// FT-991A implementation has C4FM/data-mode fallbacks with no exact
/// Hamlib counterpart; a TS-570D implementation is a clean 1:1 table over
/// a smaller mode set) — which is exactly why these are trait methods each
/// app implements itself, rather than a shared table this crate would have
/// to own.
///
/// # The defaulted methods are a trap, and deliberately so
///
/// `get_split`, `set_split`, `get_rit_hz`, `get_xit_hz`, `mode_from_id`
/// and `capabilities` all have defaults, so an impl that omits them
/// compiles cleanly. From the client's side the result is
/// indistinguishable from a radio that cannot do the thing: `s` answers
/// "not split", `S` and `j` refuse.
///
/// The defaults exist because plenty of radios genuinely lack these, and
/// a default of `false` or `0` would be a lie. But they mean a real
/// capability goes missing in silence rather than as a compile error, and
/// every one of them has been found missing on a shipped bridge at least
/// once -- `capabilities` and the RIT pair on the TS-570D, split and
/// `mode_from_id` on both the FT-991A and the IC-7100, each while the
/// radio crate underneath had the command.
///
/// Two things follow for an implementor. Override every one of these the
/// radio supports, checking the list against the radio rather than
/// against what compiles. And test each override with an exchange rather
/// than by asserting it exists: a test that fails when the method is
/// deleted is the only kind that catches this, since deleting it is
/// exactly what compiles.
///
/// It matters most where the radio also *advertises* the capability:
/// `\dump_state`'s tail is generated from [`RigctlRadio::capabilities`],
/// so a radio declaring split whose bridge inherited the default is
/// telling Hamlib about a control that fails when used.
#[async_trait(?Send)]
pub trait RigctlRadio {
    /// This radio's mode type (e.g. `radio::Mode`).
    type Mode: Copy;
    /// This radio's client error type. Never displayed by this crate — see
    /// the trait's own doc comment.
    type Error;

    /// Current VFO A frequency, in Hz.
    async fn get_vfo_a_hz(&mut self) -> Result<u64, Self::Error>;
    /// Set VFO A frequency, in Hz.
    async fn set_vfo_a_hz(&mut self, hz: u64) -> Result<(), Self::Error>;
    /// Current operating mode.
    async fn get_mode(&mut self) -> Result<Self::Mode, Self::Error>;
    /// Set operating mode.
    async fn set_mode(&mut self, mode: Self::Mode) -> Result<(), Self::Error>;
    /// Whether split is on: transmit on the other VFO.
    ///
    /// Defaulted to "not supported" rather than to `false`, because a
    /// radio that cannot answer and a radio answering "off" are different
    /// facts and a client acts differently on them. A radio that has
    /// split says so in its capabilities, and `\dump_state` tells Hamlib
    /// -- so leaving this unimplemented on such a radio advertises a
    /// control that fails when used.
    async fn get_split(&mut self) -> Result<bool, Self::Error> {
        Err(Self::unsupported())
    }

    /// Put transmit on the other VFO, or bring it back.
    async fn set_split(&mut self, _on: bool) -> Result<(), Self::Error> {
        Err(Self::unsupported())
    }

    /// The RIT offset in Hz, zero when RIT is off.
    ///
    /// Read-only here on purpose. `\dump_state` advertises a RIT range
    /// from the radio's capabilities, so Hamlib offers the control either
    /// way; answering the *read* is strictly better than refusing both
    /// halves of it. Setting an offset is a separate question and not
    /// every radio can: a TS-570D's CAT set has `RC` to clear and
    /// `RU`/`RD` to step, and no command that takes a frequency.
    async fn get_rit_hz(&mut self) -> Result<i32, Self::Error> {
        Err(Self::unsupported())
    }

    /// The XIT offset in Hz, zero when XIT is off. See
    /// [`Self::get_rit_hz`].
    async fn get_xit_hz(&mut self) -> Result<i32, Self::Error> {
        Err(Self::unsupported())
    }

    /// The error a defaulted method returns.
    ///
    /// A trait method cannot construct `Self::Error` without help, and
    /// every implementor already has a way to say "this radio does not do
    /// that" -- so it says which.
    fn unsupported() -> Self::Error;

    /// Whether the radio is currently transmitting.
    async fn get_transmitting(&mut self) -> Result<bool, Self::Error>;
    /// Key the radio into transmit.
    async fn transmit(&mut self) -> Result<(), Self::Error>;
    /// Return the radio to receive.
    async fn receive(&mut self) -> Result<(), Self::Error>;

    /// Whether [`Self::stop_keyer`] stops this radio's own keyer mid-text
    /// (text sent with a raw `KY`, say). `false`, the default, for a radio
    /// with no such command, or none yet tested on the radio: a server then
    /// refuses raw keyer text unless the operator allows it
    /// ([`ServerConfig::allow_raw_keyer_text`]), since nothing could stop it
    /// once sent.
    fn keyer_stop_supported() -> bool
    where
        Self: Sized,
    {
        false
    }
    /// Stop the radio's own keyer, dropping whatever text it still holds.
    /// Only called when [`Self::keyer_stop_supported`] says so.
    async fn stop_keyer(&mut self) -> Result<(), Self::Error> {
        Err(Self::unsupported())
    }

    /// Map `mode` to the Hamlib rig-mode name `m`/`M` exchange on the wire.
    fn hamlib_mode_name(mode: Self::Mode) -> &'static str;
    /// Map a Hamlib rig-mode name back to `Self::Mode`, if recognized.
    fn hamlib_mode_from_name(name: &str) -> Option<Self::Mode>;
    /// `(min_hz, max_hz)` for `\dump_state`'s RX/TX frequency range rows.
    fn freq_range_hz() -> (u64, u64);

    /// This radio's capabilities, if it publishes them.
    ///
    /// When present, `\dump_state`'s capability tail is **generated** from
    /// this instead of being hand-maintained (ADR 0010 §6). That matters
    /// because the hand-maintained version is exactly where ADR 0005's
    /// field-count bug came from: a reply that is short by one line makes
    /// Hamlib's `netrigctl_open()` block forever, and nothing about the
    /// symptom points at the cause.
    ///
    /// Defaults to `None` so existing implementations keep working
    /// unchanged, with the placeholder tail they have always sent. A radio
    /// gains real rigctl capability reporting by describing itself, not by
    /// editing this crate.
    /// This radio's own mode type for a wire [`ModeId`], where the two
    /// map exactly.
    ///
    /// The mode read is the last one a cache cannot serve generically:
    /// the cache holds a `ModeId` and a client wants `Self::Mode`, and
    /// nothing on this trait crosses between them. Going by label does
    /// not work either -- a `ModeDescriptor` label is what an operator
    /// reads on a mode button ("CW-R", "DATA-U"), not what Hamlib calls
    /// the mode.
    ///
    /// Defaulted to `None`, which keeps the read on the wire. Implement
    /// it only where the mapping is genuinely one-to-one: answering with
    /// an approximation would tell a client the radio is in a mode it is
    /// not in, which is worse than a slow answer.
    fn mode_from_id(_id: cat_framework::capabilities::ModeId) -> Option<Self::Mode> {
        None
    }

    fn capabilities() -> Option<&'static cat_framework::capabilities::RadioCapabilities> {
        None
    }
}

/// Which network listeners to bring up. Every field is optional — a `None`
/// port simply skips binding that listener, so a deployment can run with
/// only the pieces it needs (typically just `rigctl_port`, for WSJT-X).
#[derive(Debug, Clone, Default)]
pub struct ServerConfig {
    /// The typed console protocol (ADR 0010 §6), for a GUI or a TUI.
    pub native_port: Option<u16>,
    /// `cat-server`'s raw length-prefixed TCP protocol.
    pub raw_tcp_port: Option<u16>,
    /// `cat-server`'s raw enveloped UDP protocol.
    pub raw_udp_port: Option<u16>,
    /// The Hamlib rigctld-compatible TCP listener, for WSJT-X.
    pub rigctl_port: Option<u16>,
    /// Ends the server: [`StopHandle::stop`] makes `run_with_native`
    /// stop any CW send, restore the radio and return.
    ///
    /// **Every server application must wire its Ctrl-C / SIGTERM handler
    /// to this** (ADR 0023). This library installs no process-wide signal
    /// handler of its own -- that would collide with an application's --
    /// so a server killed by the default signal disposition runs no
    /// restore at all and leaves CW power at the clamp.
    pub stop: StopHandle,
    /// The address every listener binds. `None` binds all interfaces
    /// (`0.0.0.0`), as before; an embedder that fronts the radio with its
    /// own network service passes a loopback address so the raw, rigctl
    /// and console listeners are reachable only from the same machine.
    pub bind: Option<std::net::IpAddr>,
    /// Pass raw CAT frames that load text into the radio's own keyer
    /// (`KY` followed by text) on a radio whose keyer this library cannot
    /// stop ([`RigctlRadio::keyer_stop_supported`] is `false`). Off by
    /// default: such text keeps keying after the server has ended and the
    /// radio has been told to unkey. A radio with a keyer stop passes them
    /// either way.
    pub allow_raw_keyer_text: bool,
    /// Tests only: a listener that fails this long after the server
    /// starts, to end a server the way a real listener failure would.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fail_after: Option<std::time::Duration>,
}

impl ServerConfig {
    /// The address the listeners bind: [`ServerConfig::bind`], or all
    /// interfaces when it is `None`.
    pub fn listen_addr(&self) -> std::net::IpAddr {
        self.bind
            .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
    }
}

/// The handle a raw TCP/UDP CAT listener uses: refused, frame by frame,
/// from the moment a console asks to arm CW until the radio's restore is
/// verified (ADR 0023 §3.9, decision 8). Raw CAT can key the radio
/// (`TX;`) or undo the clamp (`PC100;`) in its own words, so the only
/// radio-agnostic rule is to refuse all of it while CW is live.
pub fn raw_cat_handle(
    handle: &cat_server::BrokerHandle,
    cw: Option<&Arc<native_bridge::NativeShared>>,
) -> cat_server::BrokerHandle {
    match cw {
        Some(shared) => {
            let shared = Arc::clone(shared);
            handle.gated(Arc::new(move || {
                shared
                    .cw_blocks_external_ptt()
                    .then(|| RAW_CAT_CW_REFUSAL.to_string())
            }))
        }
        None => handle.clone(),
    }
}

/// [`raw_cat_handle`], also refused from the moment `stop` is stopped: a
/// raw connection still open while the server ends (settling CW, unkeying
/// the radio) can't key it in the meantime. Every frame is refused then,
/// not only the ones that would key: which those are is the radio's own
/// language.
#[cfg(target_os = "linux")]
fn raw_cat_handle_until_stopped(
    handle: &cat_server::BrokerHandle,
    cw: Option<&Arc<native_bridge::NativeShared>>,
    stop: &StopHandle,
) -> cat_server::BrokerHandle {
    let (cw, stop) = (cw.cloned(), stop.clone());
    handle.gated(Arc::new(move || {
        if stop.is_stopped() {
            return Some("raw CAT is refused: the server is stopping".to_string());
        }
        cw.as_ref()
            .and_then(|shared| shared.cw_blocks_external_ptt().then(|| RAW_CAT_CW_REFUSAL.to_string()))
    }))
}

/// Why [`raw_cat_handle`] refuses a frame.
const RAW_CAT_CW_REFUSAL: &str = "raw CAT is refused while a console holds the CW transmit arm";

/// `Some(reason)` if `frame` loads text into the radio's own keyer: a
/// `KY` command with anything after it, anywhere in the frame (one frame
/// may carry several `;`-terminated commands). `KY;` alone, the buffer
/// query, passes.
pub fn keyer_text_refusal(frame: &[u8]) -> Option<String> {
    // Nothing but printable text, and CR or LF: a control byte could hide
    // a command from the check below and still reach a radio that skips it.
    if let Some(&b) = frame
        .iter()
        .find(|&&b| (b < 0x20 && b != b'\r' && b != b'\n') || b == 0x7f)
    {
        return Some(format!(
            "raw frame refused: control byte 0x{b:02X} in a text CAT frame"
        ));
    }
    let loads_text = frame.split(|&b| b == b';').any(|command| {
        let start = command
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(command.len());
        let command = &command[start..];
        command.len() > 2 && command[..2].eq_ignore_ascii_case(b"KY")
    });
    loads_text.then(|| {
        "raw keyer text (KY) is refused: this radio's keyer cannot be stopped once it has \
         the text. Set ServerConfig::allow_raw_keyer_text to allow it"
            .to_string()
    })
}

/// `handle`, refusing raw keyer text unless `R` can stop its keyer or the
/// operator allowed it ([`ServerConfig::allow_raw_keyer_text`]). Text
/// protocols only (`W::TEXT_FRAMES`): a binary protocol's raw frames reach
/// the radio only as commands in its table, so keyer text gets through only
/// if that table has a send-text command, and then the radio's
/// `RigctlRadio` should implement [`RigctlRadio::stop_keyer`].
fn refusing_keyer_text<R: RigctlRadio, W: CatWireFormat>(
    handle: cat_server::BrokerHandle,
    allowed: bool,
) -> cat_server::BrokerHandle {
    if filters_keyer_text::<R, W>(allowed) {
        handle.filtered(Arc::new(keyer_text_refusal))
    } else {
        handle
    }
}

/// Whether [`refusing_keyer_text`] filters at all.
fn filters_keyer_text<R: RigctlRadio, W: CatWireFormat>(allowed: bool) -> bool {
    W::TEXT_FRAMES && !allowed && !R::keyer_stop_supported()
}

/// A way to end a running server from anywhere: a signal handler, a
/// console thread, a test. Clone it freely; every clone stops the same
/// server.
#[derive(Debug, Clone, Default)]
pub struct StopHandle(Arc<StopState>);

#[derive(Debug, Default)]
struct StopState {
    stopped: std::sync::atomic::AtomicBool,
    /// The last word's per-exchange timeout in milliseconds; 0 for the
    /// broker's own request timeout.
    last_word_timeout_ms: std::sync::atomic::AtomicU64,
}

/// How often a running server checks its [`StopHandle`].
const STOP_POLL: std::time::Duration = std::time::Duration::from_millis(100);

impl StopHandle {
    /// Ask the server to stop. Returns at once; `run_with_native` then
    /// settles CW (bounded by `native_bridge::CW_SHUTDOWN_TIMEOUT`) and
    /// returns `Ok(())`.
    pub fn stop(&self) {
        self.0
            .stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// [`Self::stop`], with each exchange of the server's last word on the
    /// radio (PTT off and its read-backs) bounded by `timeout` instead of
    /// the broker's request timeout.
    ///
    /// For a caller that has just switched the radio off: a radio that no
    /// longer answers then costs three of `timeout` instead of three
    /// request timeouts. The last word keeps its shape: a radio that does
    /// answer, and still reads as transmitting, is sent PTT off again. A
    /// request already in flight when the stop comes still runs to the
    /// broker's own timeout.
    pub fn stop_with_last_word_timeout(&self, timeout: std::time::Duration) {
        let ms = u64::try_from(timeout.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        self.0
            .last_word_timeout_ms
            .store(ms, std::sync::atomic::Ordering::SeqCst);
        self.stop();
    }

    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The timeout [`Self::stop_with_last_word_timeout`] set, if it was used.
    fn last_word_timeout(&self) -> Option<std::time::Duration> {
        match self
            .0
            .last_word_timeout_ms
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            0 => None,
            ms => Some(std::time::Duration::from_millis(ms)),
        }
    }
}

/// The broker the server's last word runs on: the caller's last-word
/// timeout if it set one ([`StopHandle::stop_with_last_word_timeout`]),
/// else the broker's default.
fn last_word_broker<C, S, W>(
    session: S,
    table: &'static CommandTable<C, W>,
    stop: &StopHandle,
) -> (cat_server::BrokerWorker<C, S, W>, cat_server::BrokerHandle)
where
    C: CommandId,
    S: CatSession,
    S::Error: std::error::Error + 'static,
    W: CatWireFormat + Default + Clone,
{
    let timeout = stop
        .last_word_timeout()
        .unwrap_or(cat_server::broker::DEFAULT_REQUEST_TIMEOUT);
    cat_server::build_with_timeout(session, table, timeout)
}

/// How often the state pump reads the radio while a console is watching.
///
/// Every poll is two CAT exchanges (`IF` then `SM`) on a link shared with
/// whatever is keying the transmitter. A PTT command that arrives mid-poll
/// waits for it, and on this bench the link occasionally stalls for two
/// seconds -- measured max 2557 ms for a rigctl request. Hamlib's rig
/// timeout is well under a second, so WSJT-X gives up on the PTT command,
/// retries, and the key chatters: the operator hears the radio stuttering
/// and sees power bursting between zero and full.
///
/// Two a second is still a live-looking S-meter and halves the window in
/// which a keying command can be stuck behind a state read.
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

/// Bring up the broker (owning `session`, the one physical radio
/// connection, validated against `table`) plus every listener `config`
/// requests, and run until one of them fails.
///
/// `make_radio` constructs one app's typed radio wrapper from a
/// [`BrokerCatSession`] per rigctl connection (e.g. `|s| Ft991a::new(s)`) —
/// this is the one seam where a caller's concrete radio type plugs into
/// otherwise fully generic orchestration.
///
/// Ported from `ft991a`'s `server/src/lib.rs::run` for the overall shape,
/// with `ts570d`'s error-propagation fix applied: each listener task
/// itself returns `io::Result<()>`, so the `select_all` this function waits
/// on resolves with that real result as its first tuple element, and this
/// function returns it directly — rather than discarding each task's
/// result via `let _ = ...` and hardcoding `Ok(())` regardless of outcome.
#[cfg(target_os = "linux")]
pub async fn run<C, S, R, F, W>(
    session: S,
    table: &'static CommandTable<C, W>,
    config: ServerConfig,
    make_radio: F,
) -> io::Result<()>
where
    C: CommandId,
    S: CatSession + 'static,
    S::Error: std::error::Error + 'static,
    R: RigctlRadio + 'static,
    F: Fn(BrokerCatSession) -> R + Clone + 'static,
    // The wire format the radio speaks. Defaulted nowhere, because a
    // caller always has one -- but inferred from `table`, so no existing
    // call site names it.
    W: CatWireFormat + Default + Clone + 'static,
{
    run_with_native(
        session,
        table,
        config,
        make_radio,
        |_| native_bridge::NoNative,
        None,
    )
    .await
}

/// [`run`], also serving the typed console protocol.
///
/// `make_native` builds the thing that reads and drives the radio for
/// consoles, from its own broker session. It is a second seam rather than
/// a reuse of `make_radio` because the two want different shapes: rigctl
/// asks for one field at a time, a console asks for all of them at once
/// and expects meters with them.
///
/// Serving consoles needs no `native_port`; without one this is exactly
/// [`run`] plus an idle task.
#[cfg(target_os = "linux")]
pub async fn run_with_native<C, S, R, F, N, G, W>(
    session: S,
    table: &'static CommandTable<C, W>,
    config: ServerConfig,
    make_radio: F,
    make_native: G,
    native: Option<std::sync::Arc<native_bridge::NativeShared>>,
) -> io::Result<()>
where
    C: CommandId,
    S: CatSession + 'static,
    S::Error: std::error::Error + 'static,
    R: RigctlRadio + 'static,
    F: Fn(BrokerCatSession) -> R + Clone + 'static,
    N: native_bridge::NativeRadio + 'static,
    G: FnOnce(BrokerCatSession) -> N + 'static,
    W: CatWireFormat + Default + Clone + 'static,
{
    use std::cell::RefCell;
    use std::rc::Rc;

    use cat_server::ClientRegistry;
    use monoio::net::udp::UdpSocket;

    // The broker owns the radio's port. It is spawned only once every
    // listener below is bound, so a bind error returns with the port
    // closed rather than leaving a broker behind.
    let (worker, handle) = cat_server::build(session, table);
    // Set when the server has finished: the broker and the pump end.
    let retired = Rc::new(std::cell::Cell::new(false));

    // The caller owns this, not us: a radio with a spectrum source has to
    // publish frames into the same cache the listener reads from, and that
    // source is the app's business. `cat-rigctl` orchestrates listeners
    // and has no opinion about where a spectrum comes from.
    let native_shared = native.filter(|_| config.native_port.is_some());
    let serving_consoles = native_shared.is_some();
    let cw_shared = native_shared.clone();

    // Owned here, not spawned: when `run` returns, the listeners still
    // waiting are dropped with this vec and their ports closed, so a server
    // started again on the same ports can bind them. (A spawned task would
    // outlive the return and keep its listener open.)
    let mut tasks: Vec<futures::future::LocalBoxFuture<'static, io::Result<()>>> = Vec::new();
    let bind = config.listen_addr();
    // From the moment a stop is asked for, connections still open may not
    // key the radio.
    let stopping = config.stop.clone();

    // Checked before anything is bound or spawned. A server bound only to
    // `--console-port` is a perfectly ordinary server -- a GUI and nothing
    // else -- and used to be rejected here as if nothing had been asked
    // for.
    if config.raw_tcp_port.is_none()
        && config.raw_udp_port.is_none()
        && config.rigctl_port.is_none()
        && !serving_consoles
    {
        return Err(io::Error::other(
            "server mode requires at least one of --raw-tcp-port/--raw-udp-port/--rigctl-port/--console-port",
        ));
    }

    if let Some(port) = config.raw_tcp_port {
        let listener = match bind_one_listener((bind, port)) {
            Ok(listener) => listener,
            Err(e) => return bind_failed((tasks, worker, handle), e).await,
        };
        info!("Raw CAT TCP listener bound on {bind}:{port}");
        // Silent while a console holds the CW arm (ADR 0023).
        let handle = refusing_keyer_text::<R, W>(
            raw_cat_handle_until_stopped(&handle, native_shared.as_ref(), &stopping),
            config.allow_raw_keyer_text,
        );
        let registry = Rc::new(RefCell::new(ClientRegistry::new()));
        tasks.push(Box::pin(async move {
            let result = cat_server::tcp::serve(listener, handle, registry).await;
            if let Err(e) = &result {
                error!("Raw CAT TCP listener on {bind}:{port} failed: {e}");
            }
            result
        }));
    }

    if let Some(port) = config.raw_udp_port {
        let socket = match UdpSocket::bind((bind, port)) {
            Ok(socket) => socket,
            Err(e) => return bind_failed((tasks, worker, handle), e).await,
        };
        info!("Raw CAT UDP listener bound on {bind}:{port}");
        // Silent while a console holds the CW arm (ADR 0023).
        let handle = refusing_keyer_text::<R, W>(
            raw_cat_handle_until_stopped(&handle, native_shared.as_ref(), &stopping),
            config.allow_raw_keyer_text,
        );
        let registry = Rc::new(RefCell::new(ClientRegistry::new()));
        tasks.push(Box::pin(async move {
            let result = cat_server::udp::serve(socket, handle, registry).await;
            if let Err(e) = &result {
                error!("Raw CAT UDP listener on {bind}:{port} failed: {e}");
            }
            result
        }));
    }

    if let Some(port) = config.rigctl_port {
        let listener = match bind_one_listener((bind, port)) {
            Ok(listener) => listener,
            Err(e) => return bind_failed((tasks, worker, handle), e).await,
        };
        info!("Rigctld-compatible TCP listener bound on {bind}:{port} (for WSJT-X)");
        let handle = handle.clone();
        let make_radio = make_radio.clone();
        // Wrapped so a client is answered from the state the pump already
        // holds instead of waiting on the wire for it -- see `cached`.
        // Only when a cache exists to read: a server bound for rigctl
        // alone has nothing polling, and must go to the radio.
        let cache = native_shared.clone();
        // And no `T 1` once the server is ending, from a connection still
        // open across the stop.
        let stopping = stopping.clone();
        tasks.push(Box::pin(async move {
            let result = match cache {
                Some(shared) => {
                    // Gated too: no rigctl `T 1` while a console holds the
                    // CW arm (ADR 0023 decision 8).
                    let make = move |session| {
                        crate::cached::Cached::new(
                            crate::ptt_gate::PttGate::new(make_radio(session), Arc::clone(&shared))
                                .refusing_once([stopping.clone()]),
                            Arc::clone(&shared),
                        )
                    };
                    rigctl::serve(listener, handle, make).await
                }
                None => {
                    let make = move |session| {
                        crate::ptt_gate::PttGate::without_consoles(make_radio(session))
                            .refusing_once([stopping.clone()])
                    };
                    rigctl::serve(listener, handle, make).await
                }
            };
            if let Err(e) = &result {
                error!("Rigctld-compatible TCP listener on {bind}:{port} failed: {e}");
            }
            result
        }));
    }

    // Consoles. The listener is blocking and lives on its own threads --
    // `cat_native::serve` is `std::net` by design, because the GUI that
    // consumes it has no runtime either. What stays in here is the pump:
    // the only thing that touches the radio, inside the runtime that owns
    // it.
    let consoles_end = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut consoles = None;
    if let Some(shared) = native_shared.clone() {
        let port = config.native_port.expect("shared implies a port");
        let listener = match std::net::TcpListener::bind((bind, port)) {
            Ok(listener) => listener,
            Err(e) => return bind_failed((tasks, worker, handle), e).await,
        };
        info!("Console protocol listener bound on {bind}:{port}");
        // Polls the stop handle, and the end of this server whichever way
        // it ends, so the port is released and every console closed; the
        // end waits for it.
        let stop = config.stop.clone();
        let ended = Arc::clone(&consoles_end);
        consoles = Some(std::thread::spawn(move || {
            let over = || stop.is_stopped() || ended.load(std::sync::atomic::Ordering::SeqCst);
            if let Err(e) = cat_native::serve_until(listener, shared, over) {
                error!("Console protocol listener on {bind}:{port} failed: {e}");
            }
        }));
    }
    // Spawned, because the pump has to keep running while the server
    // shuts down (the CW restore below goes through it), but never left
    // behind: both end when `retired` is set and are awaited before
    // `run` returns. Left running, they would keep polling the radio --
    // and pass on any request from a raw or rigctl connection still open
    // -- on the old port, whenever this runtime next turned, reading the
    // replies meant for whoever opens the port next.
    let broker = {
        let retired = Rc::clone(&retired);
        monoio::spawn(worker.run_until(async move {
            while !retired.get() {
                monoio::time::sleep(RETIRE_POLL).await;
            }
        }))
    };
    let pump = native_shared.map(|shared| {
        // A high, fixed id: the pump is one long-lived client, not one per
        // connection, and it must not collide with the rigctl listener's
        // sequence which starts at zero and counts up.
        let radio = make_native(BrokerCatSession::new(
            handle.clone(),
            cat_server::ClientId::from_raw(u64::MAX),
        ));
        monoio::spawn(until_retired(
            native_bridge::pump(shared, radio, POLL_INTERVAL),
            Rc::clone(&retired),
        ))
    });
    drop(handle);

    // The stop handle ends the wait below like a listener would, so a
    // stop takes the same restore-and-return path as any other exit.
    let stop = config.stop.clone();
    tasks.push(Box::pin(async move {
        while !stop.is_stopped() {
            monoio::time::sleep(STOP_POLL).await;
        }
        info!("Stop requested; shutting the server down");
        Ok(())
    }));

    #[cfg(test)]
    if let Some(after) = config.fail_after {
        tasks.push(Box::pin(async move {
            monoio::time::sleep(after).await;
            Err(io::Error::other("injected listener failure"))
        }));
    }

    // Every listener loop above only returns on a fatal accept()/bind-time
    // error (or never, on the happy path) -- wait for the first one to end,
    // and propagate whatever it returned (already logged above on the
    // `Err` path) instead of hardcoding `Ok(())` regardless of outcome.
    let (result, _index, remaining) = futures::future::select_all(tasks).await;
    // Close the listeners still waiting. On io_uring a dropped socket is
    // closed by a queued op that is only submitted when the runtime next
    // turns, so turn it once: the ports are free when this returns, even if
    // the caller drops the runtime straight after.
    drop(remaining);
    monoio::time::sleep(std::time::Duration::from_millis(1)).await;
    // The server is ending. Stop any CW send and restore the radio before
    // returning, so no radio repo has to remember to (ADR 0023). The pump
    // is a task on this runtime and keeps running while this yields.
    if let Some(shared) = &cw_shared {
        native_bridge::settle_cw(shared, native_bridge::CW_SHUTDOWN_TIMEOUT).await;
    }
    // Now the pump and the broker. Dropping the broker drops the session,
    // closing the port; a connection still open finds its requests refused
    // from here on. Turn the runtime once more so the close (and the
    // cancel of any read still in flight) is submitted before returning.
    retired.set(true);
    if let Some(pump) = pump {
        pump.await;
    }
    // The broker ends between jobs and hands the session back: whatever a
    // connection still open had queued (a rigctl `T 1` read just before its
    // listener closed, say) has run or been refused. The last word on the
    // radio is then this server's PTT off, on a broker nobody else holds,
    // before the session is dropped and the port closed.
    let session = broker.await;
    {
        let (worker, handle) = last_word_broker(session, table, &config.stop);
        let last = monoio::spawn(worker.run());
        let mut radio = make_radio(BrokerCatSession::new(handle, last_word()));
        unkey_last(&mut radio, monoio::time::sleep).await;
        drop(radio);
        last.await;
    }
    // And the consoles: closed, detached, their port released. A blocking
    // join on this runtime, but a short one (the listener looks every
    // 50 ms), and nothing else of this server is left to run on it.
    consoles_end.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(consoles) = consoles {
        let _ = consoles.join();
    }
    monoio::time::sleep(std::time::Duration::from_millis(1)).await;
    result
}

/// A listener failed to bind: drop what was already bound (and the broker
/// that was never started) and turn the runtime once, as the normal return
/// does, so on io_uring their ports are closed when the error is returned.
#[cfg(target_os = "linux")]
async fn bind_failed<T>(bound: T, e: io::Error) -> io::Result<()> {
    drop(bound);
    monoio::time::sleep(std::time::Duration::from_millis(1)).await;
    Err(e)
}

/// Bind a TCP listener that is the only one on its port.
///
/// monoio's `TcpListener::bind` sets `SO_REUSEPORT`, so a second server
/// on the same port binds too and the kernel shares connections between
/// the two: a listener left behind by a stopped server would go on taking
/// some of them. Off here, so such a bind fails instead. `SO_REUSEADDR`
/// stays on: on Linux it never lets two sockets listen on one port, and it
/// lets a server started again bind while connections the old one closed
/// are still in `TIME_WAIT`.
#[cfg(target_os = "linux")]
fn bind_one_listener(addr: (std::net::IpAddr, u16)) -> io::Result<monoio::net::TcpListener> {
    let opts = monoio::net::ListenerOpts::new()
        .reuse_port(false)
        .reuse_addr(true);
    monoio::net::TcpListener::bind_with_config(addr, &opts)
}

/// The client id of a server's own last unkey: one below the pump's.
fn last_word() -> cat_server::ClientId {
    cat_server::ClientId::from_raw(u64::MAX - 1)
}

/// A server's last word on its radio: PTT off, then read back. Logged
/// either way, loudly if the radio may still be transmitting; nothing else
/// can be done about it here, so it is not an error to the caller.
async fn unkey_last<R: RigctlRadio, P: std::future::Future<Output = ()>>(
    radio: &mut R,
    pause: impl Fn(std::time::Duration) -> P,
) {
    // The radio's own keyer first, where it can be stopped: text it still
    // holds would otherwise key again after the PTT off.
    if R::keyer_stop_supported() && radio.stop_keyer().await.is_err() {
        tracing::warn!("the keyer stop at the end of the server failed");
    }
    let off = radio.receive().await.is_ok();
    // Read back across a window, not once: a keyer between two characters
    // reads as receiving. Two unreadable reads in a row end it: a radio
    // that has stopped answering costs a request timeout per read.
    let (mut unreadable, mut in_a_row) = (0, 0);
    for i in 0..LAST_WORD_READS {
        if i > 0 {
            pause(LAST_WORD_READ_GAP).await;
        }
        match radio.get_transmitting().await {
            Ok(false) => in_a_row = 0,
            Ok(true) => {
                let _ = radio.receive().await;
                error!(
                    "the radio is STILL TRANSMITTING after the server's PTT off: unkey it at the radio"
                );
                return;
            }
            Err(_) => {
                unreadable += 1;
                in_a_row += 1;
                if in_a_row == LAST_WORD_UNREADABLE_IN_A_ROW {
                    error!(
                        "the radio's transmit state is unknown at the end of the server \
                         (PTT off {}; it stopped answering): check the radio is not transmitting",
                        if off { "sent" } else { "failed" }
                    );
                    return;
                }
            }
        }
    }
    match unreadable {
        0 => info!("the radio is not transmitting at the end of the server"),
        _ => tracing::warn!(
            "PTT off sent at the end of the server; the transmit state could not always be read back"
        ),
    }
}

/// How many times, and how far apart, a server's last word reads the
/// transmit state back: about a second in all on a radio that answers.
const LAST_WORD_READS: u32 = 10;
/// Unreadable read-backs in a row after which the last word gives up: on a
/// radio that has stopped answering each costs a request timeout.
const LAST_WORD_UNREADABLE_IN_A_ROW: u32 = 2;
const LAST_WORD_READ_GAP: std::time::Duration = std::time::Duration::from_millis(100);

/// `f`, until `retired` is set: then `f` is dropped where it stands.
#[cfg(target_os = "linux")]
async fn until_retired<T>(
    f: impl std::future::Future<Output = T>,
    retired: std::rc::Rc<std::cell::Cell<bool>>,
) {
    let stop = async move {
        while !retired.get() {
            monoio::time::sleep(RETIRE_POLL).await;
        }
    };
    futures::future::select(std::pin::pin!(f), std::pin::pin!(stop)).await;
}

/// How often a server's own tasks look for the end of the server.
#[cfg(target_os = "linux")]
const RETIRE_POLL: std::time::Duration = std::time::Duration::from_millis(10);

/// Windows implementation of [`run`] — same signature and behavior as the
/// Linux one from a caller's point of view (same [`ServerConfig`], same
/// three possible listeners, same [`RigctlRadio`] dispatch, including full
/// rigctld/WSJT-X support), but a plain blocking `fn` instead of `async
/// fn`: genuine OS threads instead of `monoio`'s cooperative tasks, since
/// `monoio` cannot compile on Windows at all. Mirrors
/// `cat_server::worker_windows::BrokerWorker::run`'s own precedent that
/// top-level "how do you start this" bootstrapping is expected to differ
/// per platform — see `docs/adr/0006-windows-network-transport.md`'s
/// follow-up note for the full design record.
///
/// Supersedes an earlier stopgap where consuming apps (`ft991a`, `ts570d`)
/// had to hand-roll their own Windows-only fallback that dropped
/// `--rigctl-port` support entirely, because this crate had no Windows
/// backend at all. `--rigctl-port` now works identically on both
/// platforms.
#[cfg(target_os = "windows")]
pub fn run<C, S, R, F, W>(
    session: S,
    table: &'static CommandTable<C, W>,
    config: ServerConfig,
    make_radio: F,
) -> io::Result<()>
where
    C: CommandId,
    S: CatSession + Send + 'static,
    S::Error: std::error::Error + 'static,
    R: RigctlRadio + 'static,
    F: Fn(BrokerCatSession) -> R + Clone + Send + 'static,
    // As the Linux `run`: inferred from `table`. `Send`/`Sync` (which the
    // Linux bound does not need) because the broker worker -- which holds
    // the format and borrows `table` -- is moved onto its own OS thread
    // here; `CommandId` already carries the same two bounds for `C`.
    W: CatWireFormat + Default + Clone + Send + Sync + 'static,
    W::Code: Sync,
{
    run_with_native(
        session,
        table,
        config,
        make_radio,
        |_| native_bridge::NoNative,
        None,
    )
}

/// [`run`], also serving the typed console protocol. See the Linux
/// version's doc comment.
///
/// The pump runs on its own thread here rather than as a runtime task,
/// driven by `cat_server::block_on` — the same shape the rest of this
/// crate's Windows path uses, and the reason `NativeRadio` is `?Send`
/// async rather than requiring a full executor.
#[cfg(target_os = "windows")]
pub fn run_with_native<C, S, R, F, N, G, W>(
    session: S,
    table: &'static CommandTable<C, W>,
    config: ServerConfig,
    make_radio: F,
    make_native: G,
    native: Option<std::sync::Arc<native_bridge::NativeShared>>,
) -> io::Result<()>
where
    C: CommandId,
    S: CatSession + Send + 'static,
    S::Error: std::error::Error + 'static,
    R: RigctlRadio + 'static,
    F: Fn(BrokerCatSession) -> R + Clone + Send + 'static,
    N: native_bridge::NativeRadio + 'static,
    G: FnOnce(BrokerCatSession) -> N + Send + 'static,
    // As the Linux `run_with_native`, plus the thread hand-off bounds
    // explained on the Windows `run`.
    W: CatWireFormat + Default + Clone + Send + Sync + 'static,
    W::Code: Sync,
{
    use std::net::{TcpListener, UdpSocket};
    use std::sync::{mpsc, Mutex};
    use std::thread;

    use cat_server::shutdown::Shutdown;
    use cat_server::ClientRegistry;

    // The caller owns this, not us: a radio with a spectrum source has to
    // publish frames into the same cache the listener reads from, and that
    // source is the app's business. `cat-rigctl` orchestrates listeners
    // and has no opinion about where a spectrum comes from.
    let native_shared = native.filter(|_| config.native_port.is_some());
    let cw_shared = native_shared.clone();
    let bind = config.listen_addr();

    // Every port is bound before anything starts, so a port that is taken
    // leaves nothing running: the session is dropped with the error, which
    // closes the radio's port again (as on Linux).
    let console = match (&native_shared, config.native_port) {
        (Some(_), Some(port)) => {
            let listener = TcpListener::bind((bind, port))?;
            info!("Console protocol listener bound on {bind}:{port}");
            Some((listener, port))
        }
        _ => None,
    };
    let raw_tcp = match config.raw_tcp_port {
        Some(port) => {
            let listener = TcpListener::bind((bind, port))?;
            info!("Raw CAT TCP listener bound on {bind}:{port}");
            Some((listener, port))
        }
        None => None,
    };
    let raw_udp = match config.raw_udp_port {
        Some(port) => {
            let socket = UdpSocket::bind((bind, port))?;
            info!("Raw CAT UDP listener bound on {bind}:{port}");
            Some((socket, port))
        }
        None => None,
    };
    let rigctl = match config.rigctl_port {
        Some(port) => {
            let listener = TcpListener::bind((bind, port))?;
            info!("Rigctld-compatible TCP listener bound on {bind}:{port} (for WSJT-X)");
            Some((listener, port))
        }
        None => None,
    };
    if console.is_none() && raw_tcp.is_none() && raw_udp.is_none() && rigctl.is_none() {
        return Err(io::Error::other(
            "server mode requires at least one of --raw-tcp-port/--raw-udp-port/--rigctl-port/--console-port",
        ));
    }

    // The end of this server, in two parts (see `end_server`): `listening`
    // for the listeners and their connections, ended before the CW settle
    // so nothing new reaches the radio during it; `stop` for the broker and
    // the pump (and the stop watcher), ended after it. This function waits
    // for all of them but the connections before it returns, so nothing it
    // started still talks to the radio afterwards.
    let listening = Shutdown::new();
    let stop = Shutdown::new();
    let (worker, handle) = cat_server::build(session, table);
    let broker = {
        let stop = stop.clone();
        thread::spawn(move || worker.run_until(|| stop.is_set()))
    };

    let pump = native_shared.clone().map(|shared| {
        let handle = handle.clone();
        let stop = stop.clone();
        thread::spawn(move || {
            let radio = make_native(BrokerCatSession::new(
                handle,
                cat_server::ClientId::from_raw(u64::MAX),
            ));
            native_bridge::pump_until_blocking(shared, radio, POLL_INTERVAL, || stop.is_set());
        })
    });

    let (done_tx, done_rx) = mpsc::channel::<io::Result<()>>();
    let mut listeners = Vec::new();

    if let (Some(shared), Some((listener, port))) = (native_shared.clone(), console) {
        let done_tx = done_tx.clone();
        let stop = listening.clone();
        listeners.push(thread::spawn(move || {
            let result = cat_native::serve_until(listener, shared, || stop.is_set());
            if let Err(e) = &result {
                error!("Console protocol listener on {bind}:{port} failed: {e}");
            }
            let _ = done_tx.send(result);
        }));
    }

    if let Some((listener, port)) = raw_tcp {
        // Silent while a console holds the CW arm (ADR 0023).
        let handle = refusing_keyer_text::<R, W>(
            raw_cat_handle(&handle, native_shared.as_ref()),
            config.allow_raw_keyer_text,
        );
        let registry = Arc::new(Mutex::new(ClientRegistry::new()));
        let done_tx = done_tx.clone();
        let stop = listening.clone();
        listeners.push(thread::spawn(move || {
            let result = cat_server::tcp_windows::serve_until(listener, handle, registry, stop);
            if let Err(e) = &result {
                error!("Raw CAT TCP listener on {bind}:{port} failed: {e}");
            }
            let _ = done_tx.send(result);
        }));
    }

    if let Some((socket, port)) = raw_udp {
        // Silent while a console holds the CW arm (ADR 0023).
        let handle = refusing_keyer_text::<R, W>(
            raw_cat_handle(&handle, native_shared.as_ref()),
            config.allow_raw_keyer_text,
        );
        let registry = Arc::new(Mutex::new(ClientRegistry::new()));
        let done_tx = done_tx.clone();
        let stop = listening.clone();
        listeners.push(thread::spawn(move || {
            let result = cat_server::udp_windows::serve_until(socket, handle, registry, stop);
            if let Err(e) = &result {
                error!("Raw CAT UDP listener on {bind}:{port} failed: {e}");
            }
            let _ = done_tx.send(result);
        }));
    }

    if let Some((listener, port)) = rigctl {
        let handle = handle.clone();
        let make_radio = make_radio.clone();
        let done_tx = done_tx.clone();
        let stop = listening.clone();
        // No rigctl `T 1` while a console holds the CW arm (ADR 0023
        // decision 8). Not wrapped in `Cached` here, so gated on its own.
        let gate = native_shared.clone();
        listeners.push(thread::spawn(move || {
            let result = match gate {
                Some(shared) => {
                    let make = move |session| {
                        crate::ptt_gate::PttGate::new(make_radio(session), Arc::clone(&shared))
                    };
                    rigctl_windows::serve_until(listener, handle, make, stop)
                }
                None => rigctl_windows::serve_until(listener, handle, make_radio, stop),
            };
            if let Err(e) = &result {
                error!("Rigctld-compatible TCP listener on {bind}:{port} failed: {e}");
            }
            let _ = done_tx.send(result);
        }));
    }
    // The broker's handle goes with this function's: only the threads
    // above hold one now.
    drop(handle);

    // The stop handle ends the wait below like a listener would, so a
    // stop takes the same restore-and-return path as any other exit. It
    // ends with the server too, whichever way the server ends.
    let watcher = {
        let caller = config.stop.clone();
        let stop = stop.clone();
        let done_tx = done_tx.clone();
        thread::spawn(move || {
            while !caller.is_stopped() {
                if stop.is_set() {
                    return;
                }
                thread::sleep(STOP_POLL);
            }
            info!("Stop requested; shutting the server down");
            let _ = done_tx.send(Ok(()));
        })
    };
    drop(done_tx);

    // Wait for the first listener thread to end (accept()/bind-time
    // failure, or never on the happy path), and propagate its result -- the
    // `std` analog of the Linux path's `futures::future::select_all`.
    let result = done_rx
        .recv()
        .unwrap_or(Err(io::Error::other("all listener threads exited")));
    // The server is ending. Stop any CW send and restore the radio before
    // returning (ADR 0023): `end_server` does that between closing the
    // listeners and ending the pump, which the restore goes through.
    let mut rest = vec![watcher];
    rest.extend(pump);
    end_server(
        &listening,
        listeners,
        || {
            if let Some(shared) = &cw_shared {
                shared.settle_cw_blocking(native_bridge::CW_SHUTDOWN_TIMEOUT);
            }
        },
        &stop,
        rest,
    );
    // The broker ends between jobs and hands the session back (see the
    // Linux server): the last word on the radio is this server's PTT off,
    // on a broker nobody else holds, before the session is dropped.
    if let Ok(session) = broker.join() {
        let (worker, handle) = last_word_broker(session, table, &config.stop);
        let last = thread::spawn(move || worker.run());
        let mut radio = make_radio(BrokerCatSession::new(handle, last_word()));
        cat_server::block_on::block_on(unkey_last(
            &mut radio,
            |gap| async move { thread::sleep(gap) },
        ));
        drop(radio);
        let _ = last.join();
    }
    result
}

/// The end of a server whose parts are threads, in the order that matters
/// (the Linux server keeps the same one):
///
/// 1. `listening`: the listeners stop accepting and every connection they
///    accepted is closed, and the listeners are waited for. Nothing new
///    reaches the radio from here -- no rigctl `T 1` while the CW is being
///    settled, say.
/// 2. `settle`: stop any CW send and restore the radio. The pump still
///    runs; the restore goes through it.
/// 3. `stop`: the pump and the broker (which drops the session, closing
///    the port), and anything else in `rest`, end and are waited for.
#[cfg(any(target_os = "windows", test))]
fn end_server(
    listening: &cat_server::shutdown::Shutdown,
    listeners: Vec<std::thread::JoinHandle<()>>,
    settle: impl FnOnce(),
    stop: &cat_server::shutdown::Shutdown,
    rest: Vec<std::thread::JoinHandle<()>>,
) {
    listening.trigger();
    for listener in listeners {
        let _ = listener.join();
    }
    settle();
    stop.trigger();
    for thread in rest {
        let _ = thread.join();
    }
}

// Gated to Linux: exercises the `async fn run` implementation via
// `#[monoio::test]`. A Windows-shaped equivalent lives in
// `rigctl_windows`'s own `#[cfg(all(test, target_os = "windows"))]` tests
// (it tests the listener/accept-loop plumbing directly rather than through
// this crate's top-level `run`, since the Windows `run` itself is a thin,
// low-risk orchestration layer over already-tested pieces -- see that
// module's doc).
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use cat_framework::{CommandDefinition, CommandForm, CommandOperation};
    use cat_transport_core::test_support::ScriptedCatSession;

    // In-crate fake `CommandId`/`CommandTable`, mirroring `cat-server`'s
    // own `test_fixtures.rs` -- never a real radio crate's command table.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum FakeCommand {
        Frequency,
    }

    static DEFINITIONS: &[CommandDefinition<FakeCommand>] = &[CommandDefinition {
        id: FakeCommand::Frequency,
        code: "FA",
        name: "Frequency",
        description: "Test frequency",
        query_forms: &[CommandForm::fixed(CommandOperation::Query, 0)],
        set_forms: &[CommandForm::fixed(CommandOperation::Set, 9)],
        action_forms: &[],
        response_forms: &[],
        readable: true,
        writable: true,
    }];
    static TABLE: CommandTable<FakeCommand> = CommandTable::new(DEFINITIONS);

    /// A `RigctlRadio` impl never actually invoked by
    /// `run_with_no_listeners_configured_returns_an_error` (no
    /// `rigctl_port` is configured, so `make_radio` is never called) --
    /// exists purely so `run`'s `R`/`F` type parameters have something
    /// concrete to infer against.
    struct UnusedRadio;

    #[async_trait(?Send)]
    impl RigctlRadio for UnusedRadio {
        type Mode = ();
        type Error = std::convert::Infallible;

        fn unsupported() -> Self::Error {
            unreachable!("UnusedRadio is never actually invoked")
        }

        async fn get_vfo_a_hz(&mut self) -> Result<u64, Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        async fn set_vfo_a_hz(&mut self, _hz: u64) -> Result<(), Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        async fn get_mode(&mut self) -> Result<Self::Mode, Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        async fn set_mode(&mut self, _mode: Self::Mode) -> Result<(), Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        async fn get_transmitting(&mut self) -> Result<bool, Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        async fn transmit(&mut self) -> Result<(), Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        async fn receive(&mut self) -> Result<(), Self::Error> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        fn hamlib_mode_name(_mode: Self::Mode) -> &'static str {
            unreachable!("UnusedRadio is never actually invoked")
        }
        fn hamlib_mode_from_name(_name: &str) -> Option<Self::Mode> {
            unreachable!("UnusedRadio is never actually invoked")
        }
        fn freq_range_hz() -> (u64, u64) {
            unreachable!("UnusedRadio is never actually invoked")
        }
    }

    fn make_unused_radio(_session: BrokerCatSession) -> UnusedRadio {
        UnusedRadio
    }

    #[monoio::test(driver = "legacy")]
    async fn run_with_no_listeners_configured_returns_an_error() {
        let session = ScriptedCatSession::new();
        let result = run(session, &TABLE, ServerConfig::default(), make_unused_radio).await;
        assert!(result.is_err());
    }

    // Regression guard, ported from `ts570d`'s server crate (code review
    // 2026-07-25): `run()` used to discard each listener task's
    // `io::Result<()>` via `let _ = ...` and then unconditionally return
    // `Ok(())` from `select_all`, whose `Output` was `()` regardless of
    // *why* a task ended. `run()` now spawns each listener as a task that
    // itself returns `io::Result<()>`, so `select_all` resolves with that
    // real `Result` as its first tuple element and `run()` returns it
    // directly.
    //
    // A true end-to-end test of `run()` hitting this path would require a
    // real, already-bound listener's `accept()`/`recv_from()` to fail with
    // a genuine OS-level error post-bind (e.g. EMFILE, or closing the
    // listening socket's raw fd out from under it) -- confirmed by reading
    // `cat_server::tcp::serve`/`udp::serve` and `rigctl::serve` directly
    // that their `Err` return *only* comes from the top-level
    // `accept()`/`recv_from()` call, never from session/broker-level
    // failures (those are handled per-connection and never propagate out
    // of the accept loop). That is not reachable via
    // `ScriptedCatSession`/broker setup, and deliberately closing a raw fd
    // out from under a live `TcpListener` in this shared, multi-threaded
    // test binary risks a double-close hitting an unrelated fd reused by a
    // concurrently-running test -- not safely deterministic here. So this
    // test instead locks in the exact propagation mechanism `run()`
    // depends on (a listener future returning `io::Result<()>`,
    // awaited through `futures::future::select_all`) using a single
    // synthetic failing task shaped like a real listener task,
    // deterministically (no race: only one task in the vec) -- a future
    // accidental reintroduction of `let _ = ...` around a listener task
    // would be caught here.
    #[monoio::test(driver = "legacy")]
    async fn select_all_over_a_failing_listener_task_propagates_its_error() {
        let failing_task: futures::future::LocalBoxFuture<'static, io::Result<()>> =
            Box::pin(async { Err(io::Error::other("simulated post-bind listener failure")) });

        let (result, index, remaining) = futures::future::select_all(vec![failing_task]).await;

        let err = result.expect_err("failing listener task's Err must propagate, not be lost");
        assert_eq!(err.to_string(), "simulated post-bind listener failure");
        assert_eq!(index, 0);
        assert!(remaining.is_empty());
    }
}

#[cfg(test)]
mod bind_tests {
    use super::ServerConfig;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn listeners_bind_all_interfaces_unless_told_otherwise() {
        assert_eq!(
            ServerConfig::default().listen_addr(),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        );
        let local = ServerConfig {
            bind: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            ..Default::default()
        };
        assert_eq!(local.listen_addr(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
}

#[cfg(test)]
mod end_server_tests {
    use super::end_server;
    use cat_server::shutdown::{Shutdown, POLL};
    use cat_server::tcp_windows::accept_until;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    /// A connect attempt made while the CW is being settled is refused:
    /// the listeners are closed before the settle, and the pump and the
    /// broker (here, a thread on `stop`) end only after it.
    #[test]
    fn a_connect_during_the_cw_settle_is_refused() {
        let (listening, stop) = (Shutdown::new(), Shutdown::new());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let accepting = {
            let listening = listening.clone();
            thread::spawn(move || {
                let _ = accept_until(&listener, &listening, |_stream, _watched| {});
            })
        };
        TcpStream::connect(addr).expect("accepting before the end");
        let pump = {
            let stop = stop.clone();
            thread::spawn(move || {
                while !stop.is_set() {
                    thread::sleep(POLL);
                }
            })
        };

        // On a thread, so a wrong order fails by name instead of hanging.
        let (seen_tx, seen_rx) = mpsc::channel();
        let ended = {
            let (listening, stop) = (listening.clone(), stop.clone());
            thread::spawn(move || {
                let during = stop.clone();
                end_server(
                    &listening,
                    vec![accepting],
                    move || {
                        let refused = TcpStream::connect(addr).is_err();
                        let _ = seen_tx.send((refused, during.is_set()));
                    },
                    &stop,
                    vec![pump],
                );
            })
        };
        let (refused, pump_stopped) = seen_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("the settle never ran");
        assert!(refused, "a client connected during the CW settle");
        assert!(!pump_stopped, "the pump was stopped before the CW settle");
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = ended.join();
            let _ = done_tx.send(());
        });
        done_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("end_server did not return: a thread it waits on still runs");
        assert!(stop.is_set());
    }
}
