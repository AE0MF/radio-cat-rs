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

//! ADR 0023 T6: the supervisor wired into `NativeShared` and the pump.
//!
//! The supervisor's own rules are tested in `cw_tests.rs`. These test the
//! wiring: who may opt in, that abort overtakes the queue, that a live
//! send owns the link, that rigctl `T 1` is refused, and that nothing a
//! console gives up on is left keyed or clamped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cat_framework::capabilities::*;
use cat_native::{Command, ConsoleId, ErrorCode, RadioHost, RadioState, SenderState};

use super::*;
use crate::ptt_gate::PttGate;
use crate::RigctlRadio;

const OWNER: ConsoleId = ConsoleId::from_raw(101);
const OTHER: ConsoleId = ConsoleId::from_raw(102);

const MODES: &[ModeDescriptor] = &[ModeDescriptor {
    id: ModeId::CwUpper,
    label: "CW",
    kind: ModeKind::Cw,
    sideband: Some(Sideband::Upper),
    default_bandwidth_hz: 500,
}];
const ENDPOINTS: &[EndpointDescriptor] = &[EndpointDescriptor {
    role: EndpointRole::Cat,
    required: true,
    shareable_with: &[],
}];

const CW: CwCapability = CwCapability {
    pitch: Some(HzRange::stepped(400, 1_000, 50)),
    pitch_writable: true,
    keyer_wpm: Some(WpmRange::new(10, 60)),
    keyer_wpm_writable: true,
    break_in: &[BreakInKind::Off, BreakInKind::Semi],
    send_text: Some(CwSendText {
        max_chunk_chars: 24,
        charset: "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/?",
        pacing: CwPacing::BufferFlag,
        abort: CwAbort::DrainOnly,
        requires_break_in: None,
    }),
    tx_gate: Some(TxGateCapability {
        low_power_raw: 5,
        low_power_label: "5 W",
        power_raw: RawRange::new(5, 100),
    }),
};

static CW_RADIO: RadioCapabilities = RadioCapabilities {
    model: "CW Host Test Radio",
    endpoints: EndpointSet::new(ENDPOINTS),
    vfos: VfoCapability {
        count: 2,
        split: false,
        rit_hz: None,
        xit_hz: None,
    },
    modes: MODES,
    tuning_steps_hz: &[10],
    rx_range: FrequencyRange::new(1_800_000, 30_000_000),
    filters: FilterCapability {
        if_shift_hz: None,
        widths_hz: None,
        notch: false,
    },
    meters: MeterSet::new(&[]),
    memory: None,
    menu: None,
    signal: SignalSupport::None,
    cw: Some(CW),
};

static PLAIN_RADIO: RadioCapabilities = RadioCapabilities {
    cw: None,
    ..CW_RADIO
};

/// A radio for the pump: records every call, in order.
struct Fake {
    has_cw: bool,
    log: Vec<String>,
    power: u16,
    wpm: u16,
    /// `ready()` answers `false` this many times after each chunk.
    busy_after_send: u32,
    busy: u32,
    /// Another console aborts while this radio is applying a command.
    abort_during_apply: Option<Arc<NativeShared>>,
    /// Mirrors `power`, for a test that cannot reach the radio itself.
    power_probe: Option<Arc<std::sync::atomic::AtomicU16>>,
}

impl Fake {
    fn new(has_cw: bool) -> Self {
        Fake {
            has_cw,
            log: Vec::new(),
            power: 100,
            // Fast, so tests on the real clock wait seconds, not tens.
            wpm: 60,
            busy_after_send: 0,
            busy: 0,
            abort_during_apply: None,
            power_probe: None,
        }
    }

    fn pos(&self, prefix: &str) -> Option<usize> {
        self.log.iter().position(|l| l.starts_with(prefix))
    }

    fn any(&self, prefix: &str) -> bool {
        self.pos(prefix).is_some()
    }
}

#[async_trait(?Send)]
impl NativeRadio for Fake {
    async fn state(&mut self) -> Option<RadioState> {
        self.log.push("state".into());
        Some(RadioState {
            vfo_a_hz: 7_030_000,
            vfo_b_hz: 7_030_000,
            mode: ModeId::CwUpper,
            split: false,
            transmitting: false,
            memory_channel: None,
            if_shift_hz: None,
            filter_width_hz: None,
            meters: Vec::new(),
            levels: None,
            cw: None,
        })
    }

    async fn apply(&mut self, command: &Command) -> Result<(), String> {
        self.log.push(format!("apply {command:?}"));
        if let Some(shared) = self.abort_during_apply.take() {
            let _ = shared.apply_as(OTHER, &Command::AbortCw);
        }
        Ok(())
    }

    fn cw(&mut self) -> Option<&mut dyn NativeCw> {
        if self.has_cw {
            Some(self)
        } else {
            None
        }
    }
}

#[async_trait(?Send)]
impl NativeCw for Fake {
    async fn status(&mut self) -> Result<CwStatus, String> {
        self.log.push("status".into());
        Ok(CwStatus {
            cw_mode: true,
            transmitting: false,
            wpm: Some(self.wpm),
        })
    }
    async fn settings(&mut self) -> Option<CwSettings> {
        self.log.push("settings".into());
        Some(CwSettings {
            pitch_hz: Some(600),
            keyer_wpm: Some(self.wpm),
            break_in: Some(BreakInKind::Off),
        })
    }
    async fn set_keyer_wpm(&mut self, wpm: u16) -> Result<(), String> {
        self.log.push(format!("set_wpm {wpm}"));
        self.wpm = wpm;
        Ok(())
    }
    async fn power_raw(&mut self) -> Result<u16, String> {
        self.log.push("power".into());
        Ok(self.power)
    }
    async fn set_power_raw(&mut self, raw: u16) -> Result<(), String> {
        self.log.push(format!("set_power {raw}"));
        self.power = raw;
        if let Some(probe) = &self.power_probe {
            probe.store(raw, Ordering::SeqCst);
        }
        Ok(())
    }
    async fn break_in(&mut self) -> Result<BreakInKind, String> {
        self.log.push("break_in".into());
        Ok(BreakInKind::Off)
    }
    async fn set_break_in(&mut self, kind: BreakInKind) -> Result<(), String> {
        self.log.push(format!("set_break_in {kind:?}"));
        Ok(())
    }
    async fn ready(&mut self) -> Result<bool, String> {
        self.log.push("ready".into());
        if self.busy > 0 {
            self.busy -= 1;
            Ok(false)
        } else {
            Ok(true)
        }
    }
    async fn send_chunk(&mut self, text: &str) -> Result<(), String> {
        self.log.push(format!("send {text}"));
        self.busy = self.busy_after_send;
        Ok(())
    }
    async fn stop(&mut self) -> Result<(), String> {
        self.log.push("stop".into());
        Ok(())
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    cat_server::block_on::block_on(f)
}

struct Rig {
    shared: Arc<NativeShared>,
    radio: Fake,
    pump: PumpState,
}

impl Rig {
    fn new(caps: &'static RadioCapabilities, has_cw: bool) -> Self {
        Rig {
            shared: NativeShared::new(caps),
            radio: Fake::new(has_cw),
            pump: PumpState::default(),
        }
    }

    fn cycle(&mut self) -> Duration {
        block_on(pump_once(
            &self.shared,
            &mut self.radio,
            &mut self.pump,
            Duration::from_millis(200),
        ))
    }

    /// Run `f` on a listener-like thread while the pump turns, as `serve`
    /// and the pump do for real.
    fn on_listener<T: Send + 'static>(
        &mut self,
        f: impl FnOnce(Arc<NativeShared>) -> T + Send + 'static,
    ) -> T {
        let shared = Arc::clone(&self.shared);
        let handle = std::thread::spawn(move || f(shared));
        for _ in 0..4_000 {
            if handle.is_finished() {
                return handle.join().expect("listener thread");
            }
            self.cycle();
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the listener never got its answer");
    }

    fn arm(&mut self) -> Result<(), HostRefusal> {
        self.cycle();
        self.on_listener(|s| {
            s.apply_as(
                OWNER,
                &Command::ArmCwTransmit {
                    callsign: "N0CALL".into(),
                    dummy_load_acknowledged: true,
                    key_down_cap_s: None,
                },
            )
        })
    }

    fn send(&mut self, text: &str) -> Result<(), HostRefusal> {
        self.shared.apply_as(
            OWNER,
            &Command::SendCwText {
                text: text.to_string(),
            },
        )
    }

    /// `n` cycles a CW tick apart, as the real pump runs while CW is
    /// live -- the supervisor's waits are on the real clock here.
    fn cycles(&mut self, n: usize) {
        for _ in 0..n {
            self.cycle();
            std::thread::sleep(CW_TICK);
        }
    }
}

// ---------------------------------------------------------------------
// The opt-in
// ---------------------------------------------------------------------

#[test]
fn cw_is_offered_only_once_the_pump_has_found_a_cw_radio() {
    let mut rig = Rig::new(&CW_RADIO, true);
    assert!(!rig.shared.serves_cw(), "not before the pump has looked");
    rig.cycle();
    assert!(rig.shared.serves_cw());

    // A model that describes CW, behind a radio crate that did not
    // implement it: nothing to supervise with, so nothing offered.
    let mut rig = Rig::new(&CW_RADIO, false);
    rig.cycle();
    assert!(!rig.shared.serves_cw());

    // And the other way round.
    let mut rig = Rig::new(&PLAIN_RADIO, true);
    rig.cycle();
    assert!(!rig.shared.serves_cw());
}

#[test]
fn a_description_that_does_not_validate_is_never_served() {
    static UNGATED: RadioCapabilities = RadioCapabilities {
        cw: Some(CwCapability {
            tx_gate: None,
            ..CW
        }),
        ..CW_RADIO
    };
    let mut rig = Rig::new(&UNGATED, true);
    rig.cycle();
    assert!(!rig.shared.serves_cw());
}

#[test]
fn without_cw_an_abort_is_a_harmless_no_op() {
    let mut rig = Rig::new(&PLAIN_RADIO, false);
    rig.cycle();
    assert_eq!(rig.shared.apply_as(OWNER, &Command::AbortCw), Ok(()));
}

// ---------------------------------------------------------------------
// Arming and state
// ---------------------------------------------------------------------

#[test]
fn arming_through_the_host_clamps_power_and_shows_who_holds_it() {
    let mut rig = Rig::new(&CW_RADIO, true);
    assert_eq!(rig.arm(), Ok(()));
    assert_eq!(rig.radio.power, 5);
    let set = rig.radio.pos("set_power 5").unwrap();
    assert_eq!(rig.radio.log[set + 1], "power", "read back after the set");

    let mine = rig.shared.state_as(OWNER).cw.expect("cw state");
    assert!(mine.armed.as_ref().unwrap().mine);
    assert_eq!(mine.armed.unwrap().callsign, "N0CALL");
    let theirs = rig.shared.state_as(OTHER).cw.unwrap();
    assert!(!theirs.armed.unwrap().mine);
}

#[test]
fn cw_settings_ride_the_levels_clock() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.cycle();
    assert!(rig.radio.any("settings"));
    let cw = rig.shared.state_as(OWNER).cw.expect("cw state");
    assert_eq!(cw.pitch_hz, Some(600));
    assert_eq!(cw.keyer_wpm, Some(60));

    // Not again until the levels clock comes round.
    rig.radio.log.clear();
    rig.cycle();
    assert!(!rig.radio.any("settings"));

    let mut plain = Rig::new(&PLAIN_RADIO, true);
    plain.cycle();
    assert!(!plain.radio.any("settings"));
    assert!(plain.shared.state_as(OWNER).cw.is_none());
}

// ---------------------------------------------------------------------
// Sending, abort, and the link
// ---------------------------------------------------------------------

#[test]
fn a_live_send_owns_the_link_and_the_fast_tick() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.radio.busy_after_send = 1_000;
    rig.send("CQ CQ CQ").unwrap();
    rig.radio.log.clear();
    let wait = rig.cycle();
    assert!(rig.radio.any("send "));
    assert!(!rig.radio.any("state"), "no state poll while keying");
    assert_eq!(wait, CW_TICK);
    rig.radio.log.clear();
    let wait = rig.cycle();
    assert!(!rig.radio.any("state"));
    assert_eq!(wait, CW_TICK);
}

#[test]
fn abort_goes_out_before_anything_queued_and_nothing_follows_it() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.radio.busy_after_send = 1_000;
    rig.send("CQ CQ CQ DE N0CALL").unwrap();
    rig.cycle();
    let sent = rig
        .radio
        .log
        .iter()
        .filter(|l| l.starts_with("send "))
        .count();
    assert!(sent >= 1);

    // A console's set is waiting in the queue when another console
    // aborts. The abort is not queued behind it.
    let _reply = rig
        .shared
        .enqueue(&Command::SetFrequency {
            vfo: 0,
            hz: 7_031_000,
        })
        .unwrap();
    assert_eq!(rig.shared.apply_as(OTHER, &Command::AbortCw), Ok(()));
    rig.radio.log.clear();
    rig.cycles(20);
    let stop = rig.radio.pos("stop").expect("stopped");
    let set = rig.radio.pos("apply SetFrequency").expect("set applied");
    assert!(stop < set, "{:?}", rig.radio.log);
    assert!(!rig.radio.any("send "), "{:?}", rig.radio.log);
    // An abort does not disarm.
    assert!(rig.shared.state_as(OWNER).cw.unwrap().armed.is_some());
}

#[test]
fn only_the_owner_may_send() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    let r = rig
        .shared
        .apply_as(OTHER, &Command::SendCwText { text: "CQ".into() });
    assert_eq!(r.unwrap_err().code, ErrorCode::Forbidden);
}

#[test]
fn keyer_speed_goes_to_the_radio_but_not_mid_send() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.cycle();
    let r = rig.on_listener(|s| s.apply_as(OTHER, &Command::SetKeyerSpeed { wpm: 25 }));
    assert_eq!(r, Ok(()));
    assert!(rig.radio.any("set_wpm 25"));

    rig.arm().unwrap();
    rig.radio.busy_after_send = 1_000;
    rig.send("CQ CQ").unwrap();
    rig.cycle();
    let r = rig
        .shared
        .apply_as(OWNER, &Command::SetKeyerSpeed { wpm: 30 });
    assert_eq!(r.unwrap_err().code, ErrorCode::Forbidden);
}

// ---------------------------------------------------------------------
// Every way out restores
// ---------------------------------------------------------------------

#[test]
fn the_owner_hanging_up_restores_power() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.shared.console_detached_as(OWNER);
    rig.cycles(5);
    assert_eq!(rig.radio.power, 100);
    assert!(rig.shared.state_as(OWNER).cw.unwrap().armed.is_none());
}

#[test]
fn disarm_through_the_host_restores_and_answers_after_the_read_back() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    let r = rig.on_listener(|s| s.apply_as(OWNER, &Command::DisarmCw));
    assert_eq!(r, Ok(()));
    assert_eq!(rig.radio.power, 100);
    let set = rig
        .radio
        .log
        .iter()
        .rposition(|l| l == "set_power 100")
        .unwrap();
    assert_eq!(rig.radio.log[set + 1], "power");
}

#[test]
fn an_arm_its_console_gave_up_on_is_dropped_not_left_clamped() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.cycle();
    rig.shared.set_cw_reply_timeout(Duration::ZERO);
    // The console times out before the pump has even started arming.
    let r = rig.shared.apply_as(
        OWNER,
        &Command::ArmCwTransmit {
            callsign: "N0CALL".into(),
            dummy_load_acknowledged: true,
            key_down_cap_s: None,
        },
    );
    assert!(r.is_err());
    rig.cycles(10);
    assert_eq!(rig.radio.power, 100, "clamped, then restored");
    assert!(rig.radio.any("set_power 5"));
    assert!(rig.shared.state_as(OWNER).cw.unwrap().armed.is_none());
    assert!(rig.shared.cw_settled());
}

#[test]
fn shutdown_restores_and_then_reports_settled() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.radio.busy_after_send = 3;
    rig.send("CQ").unwrap();
    rig.cycle();
    assert!(!rig.shared.cw_settled());
    rig.shared.shutdown_cw();
    // Until the text already handed over has had time to key.
    for _ in 0..200 {
        if rig.shared.cw_settled() {
            break;
        }
        rig.cycles(1);
    }
    assert!(rig.radio.any("stop"));
    assert_eq!(rig.radio.power, 100);
    assert!(rig.shared.cw_settled());
    assert!(matches!(
        rig.shared.state_as(OWNER).cw.unwrap().sender,
        SenderState::Stopped { .. }
    ));
}

// ---------------------------------------------------------------------
// rigctl
// ---------------------------------------------------------------------

#[derive(Default)]
struct Hamlib {
    keyed: u32,
}

#[async_trait(?Send)]
impl RigctlRadio for Hamlib {
    type Mode = ModeId;
    type Error = std::io::Error;
    fn unsupported() -> Self::Error {
        std::io::Error::other("unsupported")
    }
    async fn get_vfo_a_hz(&mut self) -> Result<u64, Self::Error> {
        Ok(7_030_000)
    }
    async fn set_vfo_a_hz(&mut self, _hz: u64) -> Result<(), Self::Error> {
        Ok(())
    }
    async fn get_mode(&mut self) -> Result<Self::Mode, Self::Error> {
        Ok(ModeId::CwUpper)
    }
    async fn set_mode(&mut self, _mode: Self::Mode) -> Result<(), Self::Error> {
        Ok(())
    }
    async fn get_transmitting(&mut self) -> Result<bool, Self::Error> {
        Ok(false)
    }
    async fn transmit(&mut self) -> Result<(), Self::Error> {
        self.keyed += 1;
        Ok(())
    }
    async fn receive(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn hamlib_mode_name(_mode: Self::Mode) -> &'static str {
        "CW"
    }
    fn hamlib_mode_from_name(_name: &str) -> Option<Self::Mode> {
        Some(ModeId::CwUpper)
    }
    fn freq_range_hz() -> (u64, u64) {
        (1_800_000, 30_000_000)
    }
}

#[test]
fn rigctl_cannot_key_the_radio_while_a_console_holds_the_cw_arm() {
    let mut rig = Rig::new(&CW_RADIO, true);
    let mut gate = PttGate::new(Hamlib::default(), Arc::clone(&rig.shared));
    rig.cycle();
    assert!(
        block_on(gate.transmit()).is_ok(),
        "unarmed: WSJT-X as usual"
    );
    assert_eq!(gate.inner().keyed, 1);

    rig.arm().unwrap();
    assert!(block_on(gate.transmit()).is_err());
    assert_eq!(gate.inner().keyed, 1, "the radio never heard it");
    // Releasing is always allowed.
    assert!(block_on(gate.receive()).is_ok());

    rig.on_listener(|s| s.apply_as(OWNER, &Command::DisarmCw))
        .unwrap();
    assert!(block_on(gate.transmit()).is_ok());
    assert_eq!(gate.inner().keyed, 2);
}

#[test]
fn rigctl_cannot_key_the_radio_once_the_server_is_stopping() {
    let (asked, ended) = (crate::StopHandle::default(), crate::StopHandle::default());
    let mut gate =
        PttGate::without_consoles(Hamlib::default()).refusing_once([asked.clone(), ended.clone()]);
    assert!(block_on(gate.transmit()).is_ok(), "serving: as usual");
    assert_eq!(gate.inner().keyed, 1);

    asked.stop();
    assert!(block_on(gate.transmit()).is_err(), "once a stop is asked for");
    assert_eq!(gate.inner().keyed, 1, "the radio never heard it");
    // PTT off still goes through.
    assert!(block_on(gate.receive()).is_ok());

    // Either handle is enough.
    let other = crate::StopHandle::default();
    let mut gate = PttGate::without_consoles(Hamlib::default()).refusing_once([asked_not(), other.clone()]);
    other.stop();
    assert!(block_on(gate.transmit()).is_err(), "once the server ends");
    assert_eq!(gate.inner().keyed, 0);
    drop(ended);
}

/// A stop handle nobody stops.
fn asked_not() -> crate::StopHandle {
    crate::StopHandle::default()
}

#[test]
fn a_stop_with_a_last_word_timeout_stops_and_keeps_the_timeout() {
    let stop = crate::StopHandle::default();
    assert!(!stop.is_stopped());
    stop.stop_with_last_word_timeout(Duration::from_millis(500));
    assert!(stop.is_stopped());
    assert_eq!(stop.last_word_timeout(), Some(Duration::from_millis(500)));
    let plain = crate::StopHandle::default();
    plain.stop();
    assert_eq!(plain.last_word_timeout(), None, "a plain stop keeps the default");
    let zero = crate::StopHandle::default();
    zero.stop_with_last_word_timeout(Duration::ZERO);
    assert_eq!(zero.last_word_timeout(), Some(Duration::from_millis(1)), "never 0 (the default)");
}

#[test]
fn the_gate_passes_everything_else_through() {
    let rig = Rig::new(&CW_RADIO, true);
    let mut gate = PttGate::new(Hamlib::default(), Arc::clone(&rig.shared));
    assert_eq!(block_on(gate.get_vfo_a_hz()).unwrap(), 7_030_000);
    assert_eq!(block_on(gate.get_mode()).unwrap(), ModeId::CwUpper);
    assert_eq!(PttGate::<Hamlib>::freq_range_hz(), (1_800_000, 30_000_000));
}

#[test]
fn an_abort_arriving_mid_queue_waits_for_one_command_at_most() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.radio.busy_after_send = 1_000;
    rig.send("CQ CQ CQ").unwrap();
    rig.cycle();
    let _a = rig
        .shared
        .enqueue(&Command::SetSplit { enabled: true })
        .unwrap();
    let _b = rig
        .shared
        .enqueue(&Command::SetFrequency {
            vfo: 0,
            hz: 7_031_000,
        })
        .unwrap();
    rig.radio.abort_during_apply = Some(Arc::clone(&rig.shared));
    rig.radio.log.clear();
    rig.cycle();
    let first = rig.radio.pos("apply SetSplit").unwrap();
    let stop = rig.radio.pos("stop").expect("stopped");
    let second = rig.radio.pos("apply SetFrequency").unwrap();
    assert!(first < stop && stop < second, "{:?}", rig.radio.log);
}

// ---------------------------------------------------------------------
// The server's own exit path restores (architect, 2026-10-07)
// ---------------------------------------------------------------------

/// Turn the pump on its own thread, as the Windows server does, until
/// told to stop.
fn pump_in_background(
    mut rig: Rig,
) -> (
    Arc<NativeShared>,
    Arc<AtomicBool>,
    std::thread::JoinHandle<Rig>,
) {
    let shared = Arc::clone(&rig.shared);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !flag.load(Ordering::SeqCst) {
            rig.cycle();
            std::thread::sleep(CW_TICK);
        }
        rig
    });
    (shared, stop, handle)
}

#[test]
fn the_blocking_exit_path_restores_before_it_returns() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.radio.busy_after_send = 3;
    rig.send("CQ CQ").unwrap();
    rig.cycle();
    let (shared, stop, handle) = pump_in_background(rig);

    assert!(shared.settle_cw_blocking(Duration::from_secs(5)));
    assert!(shared.cw_settled());
    stop.store(true, Ordering::SeqCst);
    let rig = handle.join().unwrap();
    assert_eq!(rig.radio.power, 100, "restored before the server returned");
    assert!(rig.radio.any("stop"));
}

#[test]
fn an_exit_path_that_cannot_settle_says_so_and_does_not_hang() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    // No pump is turning: nothing will ever restore this radio.
    let started = std::time::Instant::now();
    assert!(!rig.shared.settle_cw_blocking(Duration::from_millis(300)));
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(300) && took < Duration::from_secs(3));
    assert!(!rig.shared.cw_settled());
}

#[test]
fn a_server_without_cw_settles_at_once() {
    let rig = Rig::new(&PLAIN_RADIO, false);
    let started = std::time::Instant::now();
    assert!(rig.shared.settle_cw_blocking(Duration::from_secs(5)));
    assert!(started.elapsed() < Duration::from_millis(100));
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn the_async_exit_path_lets_the_pump_restore() {
    // On Linux the pump is a task on the same runtime as the server, so
    // the exit path must yield to it rather than block the thread.
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    let Rig {
        shared,
        mut radio,
        mut pump,
    } = rig;
    let power = std::rc::Rc::new(std::cell::Cell::new(radio.power));
    let seen = std::rc::Rc::clone(&power);
    let task_shared = Arc::clone(&shared);
    monoio::spawn(async move {
        loop {
            let wait = pump_once(
                &task_shared,
                &mut radio,
                &mut pump,
                Duration::from_millis(200),
            )
            .await;
            seen.set(radio.power);
            monoio::time::sleep(wait).await;
        }
    });
    assert_eq!(power.get(), 5);
    assert!(settle_cw(&shared, Duration::from_secs(5)).await);
    assert_eq!(power.get(), 100);
}

// ---------------------------------------------------------------------
// The stop handle: a server's Ctrl-C reaches the restore
// ---------------------------------------------------------------------

#[test]
fn a_stop_handle_is_shared_by_its_clones() {
    let stop = crate::StopHandle::default();
    let theirs = stop.clone();
    assert!(!stop.is_stopped());
    theirs.stop();
    assert!(stop.is_stopped());
    // Send, so a signal handler on another thread can hold one.
    std::thread::spawn(move || theirs.stop()).join().unwrap();
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn stopping_the_server_mid_arm_restores_the_radio_before_it_returns() {
    use std::sync::atomic::AtomicU16;

    use cat_framework::{CommandDefinition, CommandForm, CommandOperation, CommandTable};
    use cat_transport_core::test_support::ScriptedCatSession;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {
        Frequency,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[CommandDefinition {
        id: Id::Frequency,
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
    static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    let shared = NativeShared::new(&CW_RADIO);
    let stop = crate::StopHandle::default();
    let probe = Arc::new(AtomicU16::new(100));
    let config = crate::ServerConfig {
        native_port: Some(0),
        stop: stop.clone(),
        ..crate::ServerConfig::default()
    };

    // The operator arms from a console, then hits Ctrl-C.
    let console = Arc::clone(&shared);
    let seen = Arc::clone(&probe);
    let operator = std::thread::spawn(move || {
        // A console is only offered CW once the pump has opted in.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !console.serves_cw() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let armed = console.apply_as(
            OWNER,
            &Command::ArmCwTransmit {
                callsign: "N0CALL".into(),
                dummy_load_acknowledged: true,
                key_down_cap_s: None,
            },
        );
        let clamped = seen.load(Ordering::SeqCst);
        stop.stop();
        (armed, clamped, std::time::Instant::now())
    });

    let pump_probe = Arc::clone(&probe);
    let result = crate::run_with_native(
        ScriptedCatSession::new(),
        &TABLE,
        config,
        |_session| Hamlib::default(),
        move |_session| {
            let mut radio = Fake::new(true);
            radio.power_probe = Some(pump_probe);
            radio
        },
        Some(Arc::clone(&shared)),
    )
    .await;

    let (armed, clamped, stopped_at) = operator.join().unwrap();
    // Promptly: the pump is woken by the stop, not left to finish an idle
    // sleep of up to ten seconds first.
    assert!(
        stopped_at.elapsed() < Duration::from_secs(2),
        "took {:?} from stop to restored",
        stopped_at.elapsed()
    );
    assert_eq!(armed, Ok(()));
    assert_eq!(clamped, 5, "armed at the clamp before the stop");
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        probe.load(Ordering::SeqCst),
        100,
        "restored before run_with_native returned"
    );
    assert!(shared.cw_settled());
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn raw_cat_is_refused_from_arm_until_restore() {
    use cat_framework::{CommandDefinition, CommandForm, CommandOperation, CommandTable};
    use cat_transport_core::test_support::{Exchange, ScriptedCatSession};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {
        Frequency,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[CommandDefinition {
        id: Id::Frequency,
        code: "FA",
        name: "Frequency",
        description: "Test frequency",
        query_forms: &[CommandForm::fixed(CommandOperation::Query, 0)],
        set_forms: &[CommandForm::fixed(CommandOperation::Set, 11)],
        action_forms: &[],
        response_forms: &[],
        readable: true,
        writable: true,
    }];
    static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    let (worker, handle) = cat_server::build(
        ScriptedCatSession::with_script([Exchange::new("FA;", "FA00007030000;")]),
        &TABLE,
    );
    monoio::spawn(worker.run());

    let mut rig = Rig::new(&CW_RADIO, true);
    let raw = crate::raw_cat_handle(&handle, Some(&rig.shared));
    let client = cat_server::ClientId::from_raw(9);

    rig.arm().unwrap();
    // A frame the radio would answer: refused by the gate, not by the
    // command table. The script has one exchange; if this reached the
    // radio, the read after disarm would find nothing left.
    let refused = raw.submit(client, b"FA;".to_vec()).await.unwrap();
    let refused = String::from_utf8_lossy(&refused).to_string();
    assert!(refused.contains("CW transmit arm"), "{refused}");

    rig.on_listener(|s| s.apply_as(OWNER, &Command::DisarmCw))
        .unwrap();
    let answered = raw.submit(client, b"FA;".to_vec()).await.unwrap();
    assert_eq!(answered, b"FA00007030000;".to_vec());
}

#[test]
fn keyer_speed_is_refused_from_any_console_while_armed() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    for console in [OWNER, OTHER] {
        let r = rig
            .shared
            .apply_as(console, &Command::SetKeyerSpeed { wpm: 25 });
        assert_eq!(r.unwrap_err().code, ErrorCode::Forbidden);
    }
    assert!(!rig.radio.any("set_wpm"));
}

#[test]
fn a_speed_change_queued_before_an_arm_is_not_applied_after_it() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.cycle();
    // Accepted while nothing was armed, still queued when the arm lands.
    let reply = rig
        .shared
        .enqueue(&Command::SetKeyerSpeed { wpm: 25 })
        .unwrap();
    let _ticket = rig
        .shared
        .with_cw(|sup| sup.arm(OWNER, "N0CALL", None, std::time::Instant::now()))
        .unwrap()
        .unwrap();
    rig.cycle();
    assert!(!rig.radio.any("set_wpm"), "{:?}", rig.radio.log);
    assert!(reply.try_recv().unwrap().is_err());
}

#[test]
fn a_poisoned_cw_lock_fails_closed() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.cycle();
    assert!(rig.shared.serves_cw());
    let shared = Arc::clone(&rig.shared);
    let _ = std::thread::spawn(move || {
        let _guard = shared.cw.lock().unwrap();
        panic!("poison the CW lock");
    })
    .join();
    assert!(rig.shared.cw.is_poisoned());
    // Nothing can be known, so everything is treated as live.
    assert!(
        rig.shared.cw_blocks_external_ptt(),
        "rigctl T 1 and raw CAT refused"
    );
    assert!(rig.shared.cw_live());
    assert!(!rig.shared.cw_settled());
}

#[test]
fn after_a_poisoned_lock_the_pump_still_stops_the_keyer() {
    let mut rig = Rig::new(&CW_RADIO, true);
    rig.arm().unwrap();
    rig.radio.busy_after_send = 1_000;
    rig.send("CQ CQ CQ").unwrap();
    rig.cycle();
    let shared = Arc::clone(&rig.shared);
    let _ = std::thread::spawn(move || {
        let _guard = shared.cw.lock().unwrap();
        panic!("poison the CW lock");
    })
    .join();

    // On noticing, the pump stops the keyer itself -- once.
    rig.radio.log.clear();
    rig.cycles(3);
    let stops = |r: &Rig| r.radio.log.iter().filter(|l| *l == "stop").count();
    assert_eq!(stops(&rig), 1, "{:?}", rig.radio.log);
    assert!(!rig.radio.any("send "), "and sends nothing");

    // And again for every abort a console sends afterwards.
    assert_eq!(rig.shared.apply_as(OTHER, &Command::AbortCw), Ok(()));
    rig.cycles(2);
    assert_eq!(stops(&rig), 2, "{:?}", rig.radio.log);
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_stopped_server_releases_its_ports() {
    stopped_server_releases_its_ports().await;
}

/// On io_uring a dropped socket is closed by a queued op: the same must
/// hold there.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "uring", timer_enabled = true)]
async fn a_stopped_server_releases_its_ports_on_io_uring() {
    stopped_server_releases_its_ports().await;
}

#[cfg(target_os = "linux")]
async fn stopped_server_releases_its_ports() {
    use cat_framework::{CommandDefinition, CommandForm, CommandOperation, CommandTable};
    use cat_transport_core::test_support::ScriptedCatSession;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {
        Frequency,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[CommandDefinition {
        id: Id::Frequency,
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
    static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let (console, raw) = (free(), free());
    let shared = NativeShared::new(&CW_RADIO);
    let stop = crate::StopHandle::default();
    let config = crate::ServerConfig {
        native_port: Some(console),
        raw_tcp_port: Some(raw),
        stop: stop.clone(),
        ..crate::ServerConfig::default()
    };

    // Stop once both listeners answer.
    let stopper = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        for port in [console, raw] {
            while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "port {port} never answered"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        stop.stop();
    });

    let result = crate::run_with_native(
        ScriptedCatSession::new(),
        &TABLE,
        config,
        |_session| Hamlib::default(),
        move |_session| Fake::new(true),
        Some(Arc::clone(&shared)),
    )
    .await;
    stopper.join().unwrap();
    assert!(result.is_ok(), "{result:?}");

    // A server started again on the same ports must be able to bind them,
    // as soon as this returns (a caller may drop its runtime next).
    for port in [console, raw] {
        if let Err(e) = std::net::TcpListener::bind(("127.0.0.1", port)) {
            panic!("port {port} still bound after the stop: {e}");
        }
    }
}

/// A server stopped and started again on the same ports, five times: each
/// time every port answers, each port has exactly one listener (a second
/// bind on it fails, even one that asks for `SO_REUSEPORT`), and the
/// connections the stop closed do not keep the next start from binding.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_server_restarted_on_the_same_ports_has_one_listener_each_time() {
    server_restarted_on_the_same_ports().await;
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "uring", timer_enabled = true)]
async fn a_server_restarted_on_the_same_ports_has_one_listener_each_time_on_io_uring() {
    server_restarted_on_the_same_ports().await;
}

#[cfg(target_os = "linux")]
async fn server_restarted_on_the_same_ports() {
    use std::cell::RefCell;
    use std::io::Read;
    use std::rc::Rc;

    use cat_framework::{CommandDefinition, CommandForm, CommandOperation, CommandTable};
    use cat_transport_core::test_support::ScriptedCatSession;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {
        Frequency,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[CommandDefinition {
        id: Id::Frequency,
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
    static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let ports = [free(), free(), free()];
    let [console, raw, rigctl] = ports;

    for round in 1..=5 {
        let shared = NativeShared::new(&CW_RADIO);
        let stop = crate::StopHandle::default();
        let config = crate::ServerConfig {
            native_port: Some(console),
            raw_tcp_port: Some(raw),
            rigctl_port: Some(rigctl),
            stop: stop.clone(),
            ..crate::ServerConfig::default()
        };

        // A client on every port (they answer), then a second bind on each
        // from this runtime, then the stop; the client keeps its
        // connections until the server has closed them, so the server's
        // side of each is what lingers in TIME_WAIT.
        let connected = Arc::new(AtomicBool::new(false));
        let probed = Arc::new(AtomicBool::new(false));
        let client = {
            let (connected, probed) = (Arc::clone(&connected), Arc::clone(&probed));
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                let mut conns = Vec::new();
                for port in ports {
                    loop {
                        match std::net::TcpStream::connect(("127.0.0.1", port)) {
                            Ok(conn) => break conns.push(conn),
                            Err(e) => assert!(
                                std::time::Instant::now() < deadline,
                                "round {round}: port {port} never answered: {e}"
                            ),
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                connected.store(true, Ordering::SeqCst);
                while !probed.load(Ordering::SeqCst) {
                    assert!(std::time::Instant::now() < deadline, "round {round}: never probed");
                    std::thread::sleep(Duration::from_millis(10));
                }
                stop.stop();
                for mut conn in conns {
                    conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut buf = [0u8; 256];
                    while matches!(conn.read(&mut buf), Ok(n) if n > 0) {}
                }
            })
        };
        let second_binds = Rc::new(RefCell::new(Vec::new()));
        let prober = {
            let second_binds = Rc::clone(&second_binds);
            let connected = Arc::clone(&connected);
            monoio::spawn(async move {
                // Gives up with the client, so a server that never came up
                // fails the round below instead of hanging it.
                let deadline = std::time::Instant::now() + Duration::from_secs(6);
                while !connected.load(Ordering::SeqCst) {
                    if std::time::Instant::now() > deadline {
                        return;
                    }
                    monoio::time::sleep(Duration::from_millis(10)).await;
                }
                for port in ports {
                    // monoio's plain bind asks for SO_REUSEPORT: it binds
                    // beside any listener that allowed it too.
                    let bound = monoio::net::TcpListener::bind(("0.0.0.0", port)).is_ok();
                    second_binds.borrow_mut().push((port, bound));
                }
                probed.store(true, Ordering::SeqCst);
            })
        };

        let result = crate::run_with_native(
            ScriptedCatSession::new(),
            &TABLE,
            config,
            |_session| Hamlib::default(),
            move |_session| Fake::new(true),
            Some(Arc::clone(&shared)),
        )
        .await;
        assert!(result.is_ok(), "round {round}: {result:?}");
        prober.await;
        client.join().unwrap();
        for (port, bound) in second_binds.borrow().iter() {
            assert!(!bound, "round {round}: a second listener bound port {port}");
        }
        assert_eq!(second_binds.borrow().len(), 3, "round {round}");
    }
}

/// Nothing a server started reaches the radio after it stops: not its
/// console poll, and not a raw CAT connection still open across the stop
/// (which can write: `TX1;` here). Its session -- the port -- is dropped
/// before `run_with_native` returns. A later session on the same port,
/// on the same runtime, then has the line to itself.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_stopped_server_leaves_nothing_talking_to_the_radio() {
    stopped_server_leaves_nothing_talking_to_the_radio().await;
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "uring", timer_enabled = true)]
async fn a_stopped_server_leaves_nothing_talking_to_the_radio_on_io_uring() {
    stopped_server_leaves_nothing_talking_to_the_radio().await;
}

#[cfg(target_os = "linux")]
async fn stopped_server_leaves_nothing_talking_to_the_radio() {
    use std::io::Write;
    use std::sync::Mutex;

    use cat_framework::{
        CommandDefinition, CommandForm, CommandOperation, CommandTable, ResponseDisposition,
    };
    use cat_transport_core::{CatSession, TransportError};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {
        Transmit,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[CommandDefinition {
        id: Id::Transmit,
        code: "TX",
        name: "Transmit",
        description: "Test transmit",
        query_forms: &[CommandForm::fixed(CommandOperation::Query, 0)],
        set_forms: &[CommandForm::fixed(CommandOperation::Set, 1)],
        action_forms: &[],
        response_forms: &[],
        readable: true,
        writable: true,
    }];
    static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    /// The radio: every request it is sent, and whether the server had
    /// returned by then.
    #[derive(Default)]
    struct Line {
        log: Mutex<Vec<(String, bool)>>,
        returned: AtomicBool,
        dropped: AtomicBool,
    }
    struct Radio(Arc<Line>);
    impl Drop for Radio {
        fn drop(&mut self) {
            self.0.dropped.store(true, Ordering::SeqCst);
        }
    }
    #[async_trait(?Send)]
    impl CatSession for Radio {
        type Error = TransportError;
        async fn execute(
            &mut self,
            request: &[u8],
            response: &mut Vec<u8>,
        ) -> Result<ResponseDisposition, Self::Error> {
            let text = String::from_utf8_lossy(request).into_owned();
            self.0
                .log
                .lock()
                .unwrap()
                .push((text.clone(), self.0.returned.load(Ordering::SeqCst)));
            if text == "TX;" {
                response.extend_from_slice(b"TX0;");
                Ok(ResponseDisposition::ResponseWritten)
            } else {
                Ok(ResponseDisposition::NoResponse)
            }
        }
    }

    /// A console radio that polls `TX;` through the broker.
    struct Poller(cat_server::BrokerCatSession);
    #[async_trait(?Send)]
    impl NativeRadio for Poller {
        async fn state(&mut self) -> Option<RadioState> {
            let mut reply = Vec::new();
            CatSession::execute(&mut self.0, b"TX;", &mut reply)
                .await
                .ok()?;
            None
        }
        async fn apply(&mut self, _command: &Command) -> Result<(), String> {
            Err("not in this test".into())
        }
    }

    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let (console, raw, rigctl) = (free(), free(), free());
    let line = Arc::new(Line::default());
    let shared = NativeShared::new(&CW_RADIO);
    let stop = crate::StopHandle::default();
    let config = crate::ServerConfig {
        native_port: Some(console),
        raw_tcp_port: Some(raw),
        rigctl_port: Some(rigctl),
        stop: stop.clone(),
        ..crate::ServerConfig::default()
    };

    // A raw client connects and stays connected; once the server is
    // polling, stop it; after the stop, the client writes. Whatever goes
    // wrong in it, it stops the server, so a failure fails, never hangs.
    let (stopped_tx, stopped_rx) = std::sync::mpsc::channel::<()>();
    let polled = Arc::clone(&line);

    // Two more clients, served and then idle across the stop: a raw one
    // and a rigctl one. Each must see its connection closed by the stop
    // (end of file, or an error), not silence.
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let idle = |port: u16, hello: Vec<u8>, ready: std::sync::mpsc::Sender<()>| {
        std::thread::spawn(move || -> Result<(), String> {
            use std::io::Read;
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut conn = loop {
                if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                    break c;
                }
                if std::time::Instant::now() > deadline {
                    let _ = ready.send(());
                    return Err(format!("port {port} never answered"));
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            conn.set_read_timeout(Some(Duration::from_secs(3)))
                .map_err(|e| e.to_string())?;
            // Served: an answer comes back.
            let mut buf = [0u8; 64];
            let served = conn.write_all(&hello).and_then(|()| conn.read(&mut buf));
            let _ = ready.send(());
            if !matches!(served, Ok(n) if n > 0) {
                return Err(format!("port {port}: not served: {served:?}"));
            }
            // Then nothing from this side: the stop has to end it.
            match conn.read(&mut buf) {
                Ok(0) => Ok(()),
                Err(e)
                    if !matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    Ok(())
                }
                Ok(n) => Err(format!("port {port}: {n} unexpected bytes")),
                Err(e) => Err(format!(
                    "port {port}: still open and silent after the stop ({e})"
                )),
            }
        })
    };
    let idle_raw = idle(
        raw,
        [&3u32.to_be_bytes()[..], b"TX;"].concat(),
        ready_tx.clone(),
    );
    let idle_rigctl = idle(rigctl, b"f\n".to_vec(), ready_tx.clone());
    // And a console, attached and silent (no handshake): the stop has to
    // close it too.
    let idle_console = std::thread::spawn(move || -> Result<(), String> {
        use std::io::Read;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut conn = loop {
            if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", console)) {
                break c;
            }
            if std::time::Instant::now() > deadline {
                let _ = ready_tx.send(());
                return Err("console port never answered".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let _ = ready_tx.send(());
        conn.set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let mut buf = [0u8; 64];
        match conn.read(&mut buf) {
            Ok(0) => Ok(()),
            Err(e)
                if !matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(())
            }
            Ok(n) => Err(format!("console: {n} unexpected bytes")),
            Err(e) => Err(format!(
                "console: still open and silent after the stop ({e})"
            )),
        }
    });
    let client = std::thread::spawn(move || {
        struct StopOnExit(crate::StopHandle);
        impl Drop for StopOnExit {
            fn drop(&mut self) {
                self.0.stop();
            }
        }
        let stopper = StopOnExit(stop);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut conn = loop {
            if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", raw)) {
                break c;
            }
            if std::time::Instant::now() > deadline {
                return Err("raw port never answered".to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        // A real exchange, so the connection is served, not just queued.
        use std::io::Read;
        // Raw CAT frames: a 4-byte big-endian length, then the bytes.
        let frame = |b: &[u8]| [&(b.len() as u32).to_be_bytes()[..], b].concat();
        conn.write_all(&frame(b"TX;")).map_err(|e| e.to_string())?;
        conn.set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        let mut len = [0u8; 4];
        conn.read_exact(&mut len)
            .map_err(|e| format!("raw read: {e}"))?;
        let mut reply = vec![0u8; u32::from_be_bytes(len) as usize];
        conn.read_exact(&mut reply)
            .map_err(|e| format!("raw read: {e}"))?;
        let reply = String::from_utf8_lossy(&reply).into_owned();
        while !polled.log.lock().unwrap().iter().any(|(c, _)| c == "TX;") {
            if std::time::Instant::now() > deadline {
                return Err("never polled".to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // The idle clients are served before the stop.
        for _ in 0..3 {
            let _ = ready_rx.recv_timeout(Duration::from_secs(5));
        }
        drop(stopper);
        let _ = stopped_rx.recv();
        let _ = conn.write_all(&frame(b"TX1;"));
        std::thread::sleep(Duration::from_millis(300));
        Ok(reply)
    });

    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config,
        |_session| Hamlib::default(),
        Poller,
        Some(Arc::clone(&shared)),
    )
    .await;
    line.returned.store(true, Ordering::SeqCst);
    assert!(result.is_ok(), "{result:?}");
    let _ = stopped_tx.send(()); // the client may have ended already
                                 // The runtime keeps turning, as it does for whatever runs on it next:
                                 // past the pump's idle interval (ten polls of 500 ms).
    monoio::time::sleep(Duration::from_millis(6000)).await;
    let reply = client.join().unwrap();
    assert_eq!(
        reply.as_deref(),
        Ok("TX0;"),
        "the raw client's exchange before the stop"
    );
    assert_eq!(idle_raw.join().unwrap(), Ok(()), "an idle raw client");
    assert_eq!(idle_rigctl.join().unwrap(), Ok(()), "an idle rigctl client");
    assert_eq!(idle_console.join().unwrap(), Ok(()), "an idle console");

    let log = line.log.lock().unwrap().clone();
    let after: Vec<_> = log
        .iter()
        .filter(|(_, late)| *late)
        .map(|(c, _)| c.clone())
        .collect();
    assert!(
        log.iter().any(|(c, _)| c == "TX;"),
        "it polled while running: {log:?}"
    );
    assert!(
        after.is_empty(),
        "reached the radio after the server returned: {after:?}"
    );
    assert!(
        line.dropped.load(Ordering::SeqCst),
        "the session (the port) outlived the server"
    );
}

/// The same on Windows: its server is OS threads, not runtime tasks, and
/// `run_with_native` blocks until they are done.
#[cfg(target_os = "windows")]
#[test]
fn a_stopped_server_leaves_nothing_talking_to_the_radio_on_windows() {
    use std::io::Write;
    use std::sync::Mutex;

    use cat_framework::{
        CommandDefinition, CommandForm, CommandOperation, CommandTable, ResponseDisposition,
    };
    use cat_transport_core::{CatSession, TransportError};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {
        Transmit,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[CommandDefinition {
        id: Id::Transmit,
        code: "TX",
        name: "Transmit",
        description: "Test transmit",
        query_forms: &[CommandForm::fixed(CommandOperation::Query, 0)],
        set_forms: &[CommandForm::fixed(CommandOperation::Set, 1)],
        action_forms: &[],
        response_forms: &[],
        readable: true,
        writable: true,
    }];
    static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    /// The radio: every request it is sent, and whether the server had
    /// returned by then.
    #[derive(Default)]
    struct Line {
        log: Mutex<Vec<(String, bool)>>,
        returned: AtomicBool,
        dropped: AtomicBool,
    }
    struct Radio(Arc<Line>);
    impl Drop for Radio {
        fn drop(&mut self) {
            self.0.dropped.store(true, Ordering::SeqCst);
        }
    }
    #[async_trait(?Send)]
    impl CatSession for Radio {
        type Error = TransportError;
        async fn execute(
            &mut self,
            request: &[u8],
            response: &mut Vec<u8>,
        ) -> Result<ResponseDisposition, Self::Error> {
            let text = String::from_utf8_lossy(request).into_owned();
            self.0
                .log
                .lock()
                .unwrap()
                .push((text.clone(), self.0.returned.load(Ordering::SeqCst)));
            if text == "TX;" {
                response.extend_from_slice(b"TX0;");
                Ok(ResponseDisposition::ResponseWritten)
            } else {
                Ok(ResponseDisposition::NoResponse)
            }
        }
    }

    /// A console radio that polls `TX;` through the broker.
    struct Poller(cat_server::BrokerCatSession);
    #[async_trait(?Send)]
    impl NativeRadio for Poller {
        async fn state(&mut self) -> Option<RadioState> {
            let mut reply = Vec::new();
            CatSession::execute(&mut self.0, b"TX;", &mut reply)
                .await
                .ok()?;
            None
        }
        async fn apply(&mut self, _command: &Command) -> Result<(), String> {
            Err("not in this test".into())
        }
    }

    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let (console, raw, rigctl) = (free(), free(), free());
    let line = Arc::new(Line::default());
    let shared = NativeShared::new(&CW_RADIO);
    let stop = crate::StopHandle::default();
    let config = crate::ServerConfig {
        native_port: Some(console),
        raw_tcp_port: Some(raw),
        rigctl_port: Some(rigctl),
        stop: stop.clone(),
        ..crate::ServerConfig::default()
    };

    // A raw client connects and stays connected; once the server is
    // polling, stop it; after the stop, the client writes. Whatever goes
    // wrong in it, it stops the server, so a failure fails, never hangs.
    let (stopped_tx, stopped_rx) = std::sync::mpsc::channel::<()>();
    let polled = Arc::clone(&line);

    // Two more clients, served and then idle across the stop: a raw one
    // and a rigctl one. Each must see its connection closed by the stop
    // (end of file, or an error), not silence.
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let idle = |port: u16, hello: Vec<u8>, ready: std::sync::mpsc::Sender<()>| {
        std::thread::spawn(move || -> Result<(), String> {
            use std::io::Read;
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut conn = loop {
                if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                    break c;
                }
                if std::time::Instant::now() > deadline {
                    let _ = ready.send(());
                    return Err(format!("port {port} never answered"));
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            conn.set_read_timeout(Some(Duration::from_secs(3)))
                .map_err(|e| e.to_string())?;
            // Served: an answer comes back.
            let mut buf = [0u8; 64];
            let served = conn.write_all(&hello).and_then(|()| conn.read(&mut buf));
            let _ = ready.send(());
            if !matches!(served, Ok(n) if n > 0) {
                return Err(format!("port {port}: not served: {served:?}"));
            }
            // Then nothing from this side: the stop has to end it.
            match conn.read(&mut buf) {
                Ok(0) => Ok(()),
                Err(e)
                    if !matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    Ok(())
                }
                Ok(n) => Err(format!("port {port}: {n} unexpected bytes")),
                Err(e) => Err(format!(
                    "port {port}: still open and silent after the stop ({e})"
                )),
            }
        })
    };
    let idle_raw = idle(
        raw,
        [&3u32.to_be_bytes()[..], b"TX;"].concat(),
        ready_tx.clone(),
    );
    let idle_rigctl = idle(rigctl, b"f\n".to_vec(), ready_tx.clone());
    // And a console, attached and silent (no handshake): the stop has to
    // close it too.
    let idle_console = std::thread::spawn(move || -> Result<(), String> {
        use std::io::Read;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut conn = loop {
            if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", console)) {
                break c;
            }
            if std::time::Instant::now() > deadline {
                let _ = ready_tx.send(());
                return Err("console port never answered".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let _ = ready_tx.send(());
        conn.set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let mut buf = [0u8; 64];
        match conn.read(&mut buf) {
            Ok(0) => Ok(()),
            Err(e)
                if !matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(())
            }
            Ok(n) => Err(format!("console: {n} unexpected bytes")),
            Err(e) => Err(format!(
                "console: still open and silent after the stop ({e})"
            )),
        }
    });
    let client = std::thread::spawn(move || {
        struct StopOnExit(crate::StopHandle);
        impl Drop for StopOnExit {
            fn drop(&mut self) {
                self.0.stop();
            }
        }
        let stopper = StopOnExit(stop);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut conn = loop {
            if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", raw)) {
                break c;
            }
            if std::time::Instant::now() > deadline {
                return Err("raw port never answered".to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        // A real exchange, so the connection is served, not just queued.
        use std::io::Read;
        // Raw CAT frames: a 4-byte big-endian length, then the bytes.
        let frame = |b: &[u8]| [&(b.len() as u32).to_be_bytes()[..], b].concat();
        conn.write_all(&frame(b"TX;")).map_err(|e| e.to_string())?;
        conn.set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(|e| e.to_string())?;
        let mut len = [0u8; 4];
        conn.read_exact(&mut len)
            .map_err(|e| format!("raw read: {e}"))?;
        let mut reply = vec![0u8; u32::from_be_bytes(len) as usize];
        conn.read_exact(&mut reply)
            .map_err(|e| format!("raw read: {e}"))?;
        let reply = String::from_utf8_lossy(&reply).into_owned();
        while !polled.log.lock().unwrap().iter().any(|(c, _)| c == "TX;") {
            if std::time::Instant::now() > deadline {
                return Err("never polled".to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // The idle clients are served before the stop.
        for _ in 0..3 {
            let _ = ready_rx.recv_timeout(Duration::from_secs(5));
        }
        drop(stopper);
        let _ = stopped_rx.recv();
        let _ = conn.write_all(&frame(b"TX1;"));
        std::thread::sleep(Duration::from_millis(300));
        Ok(reply)
    });

    // On a thread, so a server that never returns fails this test by name
    // instead of hanging it.
    let (ran_tx, ran_rx) = std::sync::mpsc::channel();
    {
        let (radio, shared) = (Radio(Arc::clone(&line)), Arc::clone(&shared));
        std::thread::spawn(move || {
            let result = crate::run_with_native(
                radio,
                &TABLE,
                config,
                |_session| Hamlib::default(),
                Poller,
                Some(shared),
            );
            let _ = ran_tx.send(result);
        });
    }
    let result = ran_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("run_with_native did not return within 30 s: something it started still runs");
    line.returned.store(true, Ordering::SeqCst);
    assert!(result.is_ok(), "{result:?}");
    let _ = stopped_tx.send(()); // the client may have ended already
                                 // Past the pump's idle interval (ten polls of 500 ms): a pump or a
                                 // broker thread left running would have polled by now.
    std::thread::sleep(Duration::from_millis(6000));
    let reply = client.join().unwrap();
    assert_eq!(
        reply.as_deref(),
        Ok("TX0;"),
        "the raw client's exchange before the stop"
    );
    assert_eq!(idle_raw.join().unwrap(), Ok(()), "an idle raw client");
    assert_eq!(idle_rigctl.join().unwrap(), Ok(()), "an idle rigctl client");
    assert_eq!(idle_console.join().unwrap(), Ok(()), "an idle console");

    let log = line.log.lock().unwrap().clone();
    let after: Vec<_> = log
        .iter()
        .filter(|(_, late)| *late)
        .map(|(c, _)| c.clone())
        .collect();
    assert!(
        log.iter().any(|(c, _)| c == "TX;"),
        "it polled while running: {log:?}"
    );
    assert!(
        after.is_empty(),
        "reached the radio after the server returned: {after:?}"
    );
    assert!(
        line.dropped.load(Ordering::SeqCst),
        "the session (the port) outlived the server"
    );
}

/// A server with only a console port is a server: it runs until stopped,
/// as on Linux, rather than being refused for having no raw or rigctl
/// port.
#[cfg(target_os = "windows")]
#[test]
fn a_console_only_server_runs_on_windows() {
    use cat_framework::{CommandDefinition, CommandTable};
    use cat_transport_core::test_support::ScriptedCatSession;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Id {}
    static TABLE: CommandTable<Id> = CommandTable::new(&[] as &[CommandDefinition<Id>]);

    struct Idle;
    #[async_trait(?Send)]
    impl NativeRadio for Idle {
        async fn state(&mut self) -> Option<RadioState> {
            None
        }
        async fn apply(&mut self, _command: &Command) -> Result<(), String> {
            Err("not in this test".into())
        }
    }

    let console = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let stop = crate::StopHandle::default();
    let config = crate::ServerConfig {
        native_port: Some(console),
        stop: stop.clone(),
        ..crate::ServerConfig::default()
    };
    let (ran_tx, ran_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = crate::run_with_native(
            ScriptedCatSession::new(),
            &TABLE,
            config,
            |_session| Hamlib::default(),
            |_session| Idle,
            Some(NativeShared::new(&CW_RADIO)),
        );
        let _ = ran_tx.send(result);
    });

    // Served: a console connects.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let served = loop {
        if std::net::TcpStream::connect(("127.0.0.1", console)).is_ok() {
            break true;
        }
        if std::time::Instant::now() > deadline {
            break false;
        }
        if let Ok(early) = ran_rx.try_recv() {
            panic!("the console-only server ended before its stop: {early:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    stop.stop();
    let result = ran_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("run_with_native did not return within 30 s of its stop");
    assert!(served, "the console port never answered");
    assert!(result.is_ok(), "{result:?}");
}

/// A radio left keyed when the server ends is unkeyed by it.
///
/// A rigctl client keys the radio (`T 1`), then the server is stopped with
/// it still keyed. The server's last word, after everything a connection
/// could still have queued, is PTT off, read back: the radio is unkeyed,
/// `TX0;` and its read-back are the last two requests it sees, and only
/// then is the session (the port) dropped.
mod last_word {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use async_trait::async_trait;
    use cat_framework::{
        CommandDefinition, CommandForm, CommandOperation, CommandTable, ResponseDisposition,
    };
    use cat_native::{Command, ModeId, RadioState};
    use cat_server::BrokerCatSession;
    use cat_transport_core::{CatSession, TransportError};

    use crate::native_bridge::NativeRadio;
    use crate::RigctlRadio;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Id {
        Transmit,
        KeyerStop,
        KeyerText,
    }
    static DEFINITIONS: &[CommandDefinition<Id>] = &[
        CommandDefinition {
            id: Id::Transmit,
            code: "TX",
            name: "Transmit",
            description: "Test transmit",
            query_forms: &[CommandForm::fixed(CommandOperation::Query, 0)],
            set_forms: &[CommandForm::fixed(CommandOperation::Set, 1)],
            action_forms: &[],
            response_forms: &[],
            readable: true,
            writable: true,
        },
        CommandDefinition {
            id: Id::KeyerStop,
            code: "RX",
            name: "Keyer stop",
            description: "Test keyer stop",
            query_forms: &[],
            set_forms: &[],
            action_forms: &[CommandForm::fixed(CommandOperation::Action, 0)],
            response_forms: &[],
            readable: false,
            writable: true,
        },
        CommandDefinition {
            id: Id::KeyerText,
            code: "KY",
            name: "Keyer text",
            description: "Test keyer text",
            query_forms: &[CommandForm::fixed(CommandOperation::Query, 0)],
            set_forms: &[CommandForm::variable(CommandOperation::Set, 1, 25)],
            action_forms: &[],
            response_forms: &[],
            readable: true,
            writable: true,
        },
    ];
    pub(super) static TABLE: CommandTable<Id> = CommandTable::new(DEFINITIONS);

    /// The radio: keyed or not, and every request it was sent.
    #[derive(Default)]
    pub(super) struct Line {
        pub keyed: AtomicBool,
        pub log: Mutex<Vec<String>>,
        pub dropped: AtomicBool,
        /// PTT offs the radio ignores before it obeys one: a keyer still
        /// sending holds it in transmit.
        pub ignore_offs: AtomicU32,
        /// After its first PTT off the radio stops answering reads.
        pub mute_after_off: AtomicBool,
        pub off_seen: AtomicBool,
        /// Switched off: nothing is ever answered, every request waits
        /// until whoever sent it gives up.
        pub off: AtomicBool,
    }
    pub(super) struct Radio(pub Arc<Line>);
    impl Drop for Radio {
        fn drop(&mut self) {
            self.0.dropped.store(true, Ordering::SeqCst);
        }
    }
    #[async_trait(?Send)]
    impl CatSession for Radio {
        type Error = TransportError;
        async fn execute(
            &mut self,
            request: &[u8],
            response: &mut Vec<u8>,
        ) -> Result<ResponseDisposition, Self::Error> {
            let text = String::from_utf8_lossy(request).into_owned();
            self.0.log.lock().unwrap().push(text.clone());
            if self.0.off.load(Ordering::SeqCst) {
                return futures::future::pending().await;
            }
            match text.as_str() {
                "TX1;" => self.0.keyed.store(true, Ordering::SeqCst),
                "TX0;" => {
                    self.0.off_seen.store(true, Ordering::SeqCst);
                    let ignored = self.0.ignore_offs.load(Ordering::SeqCst);
                    if ignored > 0 {
                        self.0.ignore_offs.store(ignored - 1, Ordering::SeqCst);
                    } else {
                        self.0.keyed.store(false, Ordering::SeqCst);
                    }
                }
                "TX;"
                    if self.0.mute_after_off.load(Ordering::SeqCst)
                        && self.0.off_seen.load(Ordering::SeqCst) => {}
                "TX;" => {
                    let on = self.0.keyed.load(Ordering::SeqCst);
                    response.extend_from_slice(if on { b"TX1;" } else { b"TX0;" });
                    return Ok(ResponseDisposition::ResponseWritten);
                }
                _ => {}
            }
            Ok(ResponseDisposition::NoResponse)
        }
    }

    /// The rigctl radio: transmit as `TX` through the broker.
    pub(super) struct Talker(pub BrokerCatSession);
    impl Talker {
        pub(super) async fn send(&mut self, bytes: &[u8]) -> Result<Vec<u8>, std::io::Error> {
            let mut reply = Vec::new();
            CatSession::execute(&mut self.0, bytes, &mut reply)
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            Ok(reply)
        }
    }
    #[async_trait(?Send)]
    impl RigctlRadio for Talker {
        type Mode = ModeId;
        type Error = std::io::Error;
        fn unsupported() -> Self::Error {
            std::io::Error::other("unsupported")
        }
        async fn get_vfo_a_hz(&mut self) -> Result<u64, Self::Error> {
            Ok(7_030_000)
        }
        async fn set_vfo_a_hz(&mut self, _hz: u64) -> Result<(), Self::Error> {
            Ok(())
        }
        async fn get_mode(&mut self) -> Result<Self::Mode, Self::Error> {
            Ok(ModeId::CwUpper)
        }
        async fn set_mode(&mut self, _mode: Self::Mode) -> Result<(), Self::Error> {
            Ok(())
        }
        async fn get_transmitting(&mut self) -> Result<bool, Self::Error> {
            match self.send(b"TX;").await?.as_slice() {
                b"TX1;" => Ok(true),
                b"TX0;" => Ok(false),
                other => Err(std::io::Error::other(format!("{other:?}"))),
            }
        }
        async fn transmit(&mut self) -> Result<(), Self::Error> {
            self.send(b"TX1;").await.map(drop)
        }
        async fn receive(&mut self) -> Result<(), Self::Error> {
            self.send(b"TX0;").await.map(drop)
        }
        fn hamlib_mode_name(_mode: Self::Mode) -> &'static str {
            "CW"
        }
        fn hamlib_mode_from_name(_name: &str) -> Option<Self::Mode> {
            Some(ModeId::CwUpper)
        }
        fn freq_range_hz() -> (u64, u64) {
            (1_800_000, 30_000_000)
        }
    }

    /// A radio whose keyer can be stopped (here with `RX;`).
    pub(super) struct Stoppable(pub Talker);
    #[async_trait(?Send)]
    impl RigctlRadio for Stoppable {
        type Mode = ModeId;
        type Error = std::io::Error;
        fn unsupported() -> Self::Error {
            Talker::unsupported()
        }
        async fn get_vfo_a_hz(&mut self) -> Result<u64, Self::Error> {
            self.0.get_vfo_a_hz().await
        }
        async fn set_vfo_a_hz(&mut self, hz: u64) -> Result<(), Self::Error> {
            self.0.set_vfo_a_hz(hz).await
        }
        async fn get_mode(&mut self) -> Result<Self::Mode, Self::Error> {
            self.0.get_mode().await
        }
        async fn set_mode(&mut self, mode: Self::Mode) -> Result<(), Self::Error> {
            self.0.set_mode(mode).await
        }
        async fn get_transmitting(&mut self) -> Result<bool, Self::Error> {
            self.0.get_transmitting().await
        }
        async fn transmit(&mut self) -> Result<(), Self::Error> {
            self.0.transmit().await
        }
        async fn receive(&mut self) -> Result<(), Self::Error> {
            self.0.receive().await
        }
        fn keyer_stop_supported() -> bool {
            true
        }
        async fn stop_keyer(&mut self) -> Result<(), Self::Error> {
            self.0.send(b"RX;").await.map(drop)
        }
        fn hamlib_mode_name(mode: Self::Mode) -> &'static str {
            Talker::hamlib_mode_name(mode)
        }
        fn hamlib_mode_from_name(name: &str) -> Option<Self::Mode> {
            Talker::hamlib_mode_from_name(name)
        }
        fn freq_range_hz() -> (u64, u64) {
            Talker::freq_range_hz()
        }
    }

    /// No console radio in this test.
    pub(super) struct Idle;
    #[async_trait(?Send)]
    impl NativeRadio for Idle {
        async fn state(&mut self) -> Option<RadioState> {
            None
        }
        async fn apply(&mut self, _command: &Command) -> Result<(), String> {
            Err("not in this test".into())
        }
    }

    /// A rigctl client that keys the radio, then stops the server (on
    /// every way out, so a failure fails rather than hangs). `Ok` once the
    /// radio was keyed through it.
    pub(super) fn key_then_stop(
        port: u16,
        line: Arc<Line>,
        stop: crate::StopHandle,
    ) -> std::thread::JoinHandle<Result<(), String>> {
        key_then(port, line, move || stop.stop())
    }

    /// [`key_then_stop`], ending with `then` (which stops the server) in
    /// place of a plain stop.
    pub(super) fn key_then(
        port: u16,
        line: Arc<Line>,
        then: impl FnOnce() + Send + 'static,
    ) -> std::thread::JoinHandle<Result<(), String>> {
        std::thread::spawn(move || {
            struct StopOnExit<T: FnOnce()>(Option<T>);
            impl<T: FnOnce()> Drop for StopOnExit<T> {
                fn drop(&mut self) {
                    if let Some(then) = self.0.take() {
                        then();
                    }
                }
            }
            let _stopper = StopOnExit(Some(then));
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut conn = loop {
                if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                    break c;
                }
                if Instant::now() > deadline {
                    return Err("rigctl port never answered".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            conn.set_read_timeout(Some(Duration::from_secs(3)))
                .map_err(|e| e.to_string())?;
            conn.write_all(b"T 1\n").map_err(|e| e.to_string())?;
            let mut buf = [0u8; 64];
            let n = conn.read(&mut buf).map_err(|e| e.to_string())?;
            if !line.keyed.load(Ordering::SeqCst) {
                return Err(format!(
                    "T 1 did not key the radio: {:?}",
                    String::from_utf8_lossy(&buf[..n])
                ));
            }
            Ok(())
        })
    }

    /// After the server returned.
    pub(super) fn check(line: &Line) {
        assert!(
            !line.keyed.load(Ordering::SeqCst),
            "the radio was left transmitting: {:?}",
            line.log.lock().unwrap()
        );
        let log = line.log.lock().unwrap().clone();
        let off = log
            .iter()
            .rposition(|c| c == "TX0;")
            .unwrap_or_else(|| panic!("no PTT off: {log:?}"));
        let after = &log[off + 1..];
        assert!(
            after.len() >= 10 && after.iter().all(|c| c == "TX;"),
            "PTT off, then only its read-backs, across the window: {log:?}"
        );
        assert!(
            line.dropped.load(Ordering::SeqCst),
            "the session (the port) outlived the server"
        );
    }

    pub(super) fn config(rigctl: u16, stop: crate::StopHandle) -> crate::ServerConfig {
        crate::ServerConfig {
            rigctl_port: Some(rigctl),
            stop,
            ..crate::ServerConfig::default()
        }
    }

    pub(super) fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }
}

#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_radio_left_keyed_is_unkeyed_before_the_server_returns() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    let client = key_then_stop(port, Arc::clone(&line), stop.clone());
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    check(&line);
}

#[cfg(target_os = "windows")]
#[test]
fn a_radio_left_keyed_is_unkeyed_before_the_server_returns_on_windows() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    let client = key_then_stop(port, Arc::clone(&line), stop.clone());
    let (ran_tx, ran_rx) = std::sync::mpsc::channel();
    {
        let line = Arc::clone(&line);
        std::thread::spawn(move || {
            let _ = ran_tx.send(crate::run_with_native(
                Radio(line),
                &TABLE,
                config(port, stop),
                Talker,
                |_session| Idle,
                None,
            ));
        });
    }
    let result = ran_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("run_with_native did not return within 30 s");
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    check(&line);
}

/// A Linux server ended by a listener failing, not by its stop handle,
/// still ends its console listener: it returns (the failure), the console
/// connected to it sees the close, and the console port is free again.
#[cfg(target_os = "linux")]
#[test]
fn a_server_ended_by_a_listener_failure_closes_its_consoles_and_returns() {
    use last_word::*;
    let (console, rigctl) = (free_port(), free_port());
    let stop = crate::StopHandle::default();
    let config = crate::ServerConfig {
        native_port: Some(console),
        fail_after: Some(Duration::from_millis(300)),
        ..config(rigctl, stop.clone())
    };
    let (ran_tx, ran_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut rt = monoio::RuntimeBuilder::<monoio::LegacyDriver>::new()
            .enable_timer()
            .build()
            .unwrap();
        let line = Arc::new(Line::default());
        let result = rt.block_on(crate::run_with_native(
            Radio(line),
            &TABLE,
            config,
            Talker,
            |_session| Idle,
            Some(NativeShared::new(&CW_RADIO)),
        ));
        let _ = ran_tx.send(result);
    });

    // A console, connected before the failure.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut conn = loop {
        if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", console)) {
            break c;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "console port never answered"
        );
        std::thread::sleep(Duration::from_millis(10));
    };

    let result = ran_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("run_with_native did not return within 30 s of a listener failing");
    assert!(
        matches!(&result, Err(e) if e.to_string() == "injected listener failure"),
        "{result:?}"
    );
    use std::io::Read;
    conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut b = [0u8; 16];
    let seen = conn.read(&mut b);
    assert!(
        matches!(&seen, Ok(0))
            || matches!(&seen, Err(e) if !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
        "the console is still open after the server returned: {seen:?}"
    );
    std::net::TcpListener::bind(("127.0.0.1", console)).expect("the console port is released");
    drop(stop);
}

#[test]
fn keyer_text_is_found_anywhere_in_a_frame() {
    use crate::keyer_text_refusal as refuse;
    for frame in [
        &b"KY CQ CQ;"[..],
        b"KY1;",
        b"FA00014074000;KY CQ;",
        b"FA00014074000; KY CQ;",
        b"ky test;",
        b"KY CQ",
    ] {
        let reason =
            refuse(frame).unwrap_or_else(|| panic!("{:?} passed", String::from_utf8_lossy(frame)));
        assert!(reason.contains("allow_raw_keyer_text"), "{reason}");
    }
    for frame in [
        &b"KY;"[..],
        b"FA;",
        b"FA00014074000;",
        b"TX1;",
        b"",
        b"SKY1;",
    ] {
        assert_eq!(refuse(frame), None, "{:?}", String::from_utf8_lossy(frame));
    }
}

/// A radio with a keyer stop has it sent before the PTT off.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn the_keyer_is_stopped_before_the_ptt_off() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    let client = key_then_stop(port, Arc::clone(&line), stop.clone());
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        |session| Stoppable(Talker(session)),
        |_session| Idle,
        None,
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    check(&line);
    let log = line.log.lock().unwrap().clone();
    let off = log.iter().rposition(|c| c == "TX0;").unwrap();
    assert_eq!(
        log[off - 1],
        "RX;",
        "the keyer stop just before PTT off: {log:?}"
    );
}

/// Raw keyer text is refused, anywhere in a frame, on a radio whose keyer
/// cannot be stopped, and never reaches it.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn raw_keyer_text_is_refused_on_a_radio_with_no_keyer_stop() {
    use last_word::*;
    use std::io::{Read, Write};
    let (raw, rigctl) = (free_port(), free_port());
    let (line, stop) = (Arc::new(Line::default()), crate::StopHandle::default());
    let config = crate::ServerConfig {
        raw_tcp_port: Some(raw),
        ..config(rigctl, stop.clone())
    };
    let client = std::thread::spawn(move || -> Result<Vec<String>, String> {
        struct StopOnExit(crate::StopHandle);
        impl Drop for StopOnExit {
            fn drop(&mut self) {
                self.0.stop();
            }
        }
        let _stopper = StopOnExit(stop);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut conn = loop {
            if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", raw)) {
                break c;
            }
            if std::time::Instant::now() > deadline {
                return Err("raw port never answered".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        conn.set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        // Keyer text alone, which this radio's table accepts, and in the
        // middle of a frame.
        let mut replies = Vec::new();
        for frame in [&b"KY CQ;"[..], b"FA00014074000;KY CQ;"] {
            conn.write_all(&[&(frame.len() as u32).to_be_bytes()[..], frame].concat())
                .map_err(|e| e.to_string())?;
            let mut len = [0u8; 4];
            conn.read_exact(&mut len).map_err(|e| e.to_string())?;
            let mut reply = vec![0u8; u32::from_be_bytes(len) as usize];
            conn.read_exact(&mut reply).map_err(|e| e.to_string())?;
            replies.push(String::from_utf8_lossy(&reply).into_owned());
        }
        Ok(replies)
    });
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config,
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    let replies = client.join().unwrap().expect("the raw client");
    let log = line.log.lock().unwrap().clone();
    assert!(
        !log.iter().any(|c| c.contains("KY") || c.starts_with("FA")),
        "keyer text reached the radio: {log:?}"
    );
    for reply in &replies {
        assert!(
            reply.starts_with("ERR ") && reply.contains("allow_raw_keyer_text"),
            "{replies:?}"
        );
    }
}

#[cfg(target_os = "windows")]
#[test]
fn raw_keyer_text_is_refused_on_a_radio_with_no_keyer_stop_on_windows() {
    use last_word::*;
    use std::io::{Read, Write};
    let (raw, rigctl) = (free_port(), free_port());
    let (line, stop) = (Arc::new(Line::default()), crate::StopHandle::default());
    let config = crate::ServerConfig {
        raw_tcp_port: Some(raw),
        ..config(rigctl, stop.clone())
    };
    let client = std::thread::spawn(move || -> Result<Vec<String>, String> {
        struct StopOnExit(crate::StopHandle);
        impl Drop for StopOnExit {
            fn drop(&mut self) {
                self.0.stop();
            }
        }
        let _stopper = StopOnExit(stop);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut conn = loop {
            if let Ok(c) = std::net::TcpStream::connect(("127.0.0.1", raw)) {
                break c;
            }
            if std::time::Instant::now() > deadline {
                return Err("raw port never answered".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        conn.set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        // Keyer text alone, which this radio's table accepts, and in the
        // middle of a frame.
        let mut replies = Vec::new();
        for frame in [&b"KY CQ;"[..], b"FA00014074000;KY CQ;"] {
            conn.write_all(&[&(frame.len() as u32).to_be_bytes()[..], frame].concat())
                .map_err(|e| e.to_string())?;
            let mut len = [0u8; 4];
            conn.read_exact(&mut len).map_err(|e| e.to_string())?;
            let mut reply = vec![0u8; u32::from_be_bytes(len) as usize];
            conn.read_exact(&mut reply).map_err(|e| e.to_string())?;
            replies.push(String::from_utf8_lossy(&reply).into_owned());
        }
        Ok(replies)
    });
    let (ran_tx, ran_rx) = std::sync::mpsc::channel();
    {
        let line = Arc::clone(&line);
        std::thread::spawn(move || {
            let _ = ran_tx.send(crate::run_with_native(
                Radio(line),
                &TABLE,
                config,
                Talker,
                |_session| Idle,
                None,
            ));
        });
    }
    let result = ran_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("run_with_native did not return within 30 s");
    assert!(result.is_ok(), "{result:?}");
    let replies = client.join().unwrap().expect("the raw client");
    let log = line.log.lock().unwrap().clone();
    assert!(
        !log.iter().any(|c| c.contains("KY") || c.starts_with("FA")),
        "keyer text reached the radio: {log:?}"
    );
    for reply in &replies {
        assert!(
            reply.starts_with("ERR ") && reply.contains("allow_raw_keyer_text"),
            "{replies:?}"
        );
    }
}

#[cfg(target_os = "windows")]
#[test]
fn the_keyer_is_stopped_before_the_ptt_off_on_windows() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    let client = key_then_stop(port, Arc::clone(&line), stop.clone());
    let (ran_tx, ran_rx) = std::sync::mpsc::channel();
    {
        let line = Arc::clone(&line);
        std::thread::spawn(move || {
            let _ = ran_tx.send(crate::run_with_native(
                Radio(line),
                &TABLE,
                config(port, stop),
                |session| Stoppable(Talker(session)),
                |_session| Idle,
                None,
            ));
        });
    }
    let result = ran_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("run_with_native did not return within 30 s");
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    check(&line);
    let log = line.log.lock().unwrap().clone();
    let off = log.iter().rposition(|c| c == "TX0;").unwrap();
    assert_eq!(
        log[off - 1],
        "RX;",
        "the keyer stop just before PTT off: {log:?}"
    );
}

#[test]
fn control_bytes_are_refused_in_a_text_frame() {
    use crate::keyer_text_refusal as refuse;
    for frame in [
        &b"\x0BKY CQ;"[..],
        b"AG0\x0BKY CQ;",
        b"FA00014074000;\x00",
        b"FA\x7F;",
        b"\tKY CQ;",
    ] {
        let reason =
            refuse(frame).unwrap_or_else(|| panic!("{:?} passed", String::from_utf8_lossy(frame)));
        assert!(reason.contains("control byte"), "{reason}");
    }
    for frame in [&b"FA;\r\n"[..], b"FA00014074000;\n", b"TX1;"] {
        assert_eq!(refuse(frame), None, "{:?}", String::from_utf8_lossy(frame));
    }
}

/// Text protocols only: a binary protocol's raw frames are never filtered,
/// and a radio with a keyer stop or an operator's allowance turns it off.
#[test]
fn only_text_protocols_without_a_keyer_stop_filter_raw_frames() {
    use cat_framework::{civ::CivFormat, wire_format::AsciiLineFormat};
    use last_word::*;
    assert!(crate::filters_keyer_text::<Talker, AsciiLineFormat>(false));
    assert!(!crate::filters_keyer_text::<Talker, AsciiLineFormat>(true));
    assert!(!crate::filters_keyer_text::<Stoppable, AsciiLineFormat>(
        false
    ));
    assert!(!crate::filters_keyer_text::<Talker, CivFormat>(false));
}

/// A radio still transmitting at the first read-back (its keyer held it)
/// is sent PTT off again, and ends unkeyed.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_radio_still_keyed_after_the_ptt_off_is_sent_it_again() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    line.ignore_offs.store(1, Ordering::SeqCst);
    let client = key_then_stop(port, Arc::clone(&line), stop.clone());
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    let log = line.log.lock().unwrap().clone();
    assert!(
        !line.keyed.load(Ordering::SeqCst),
        "the radio was left transmitting: {log:?}"
    );
    assert_eq!(log.iter().filter(|c| *c == "TX0;").count(), 2, "{log:?}");
}

/// A radio that stops answering costs two read-backs, not ten.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_radio_that_stops_answering_ends_the_read_backs_after_two() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    line.mute_after_off.store(true, Ordering::SeqCst);
    let client = key_then_stop(port, Arc::clone(&line), stop.clone());
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    let log = line.log.lock().unwrap().clone();
    let off = log.iter().rposition(|c| c == "TX0;").unwrap();
    assert_eq!(
        log[off + 1..],
        ["TX;", "TX;"],
        "read-backs after the PTT off: {log:?}"
    );
}

/// A server whose radio is already switched off when it is stopped (an
/// automatic power-off, say) still returns, within the last word's bound:
/// the PTT off and both read-backs each wait out the broker's request
/// timeout, and nothing waits longer. With no consoles nothing else is in
/// flight; the case with a console polling is the next test.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_server_whose_radio_is_off_stops_within_the_last_words_bound() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    line.off.store(true, Ordering::SeqCst);
    let asked = Arc::new(std::sync::Mutex::new(None));
    let stopper = {
        let (stop, asked) = (stop.clone(), Arc::clone(&asked));
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
                assert!(std::time::Instant::now() < deadline, "rigctl port never answered");
                std::thread::sleep(Duration::from_millis(10));
            }
            *asked.lock().unwrap() = Some(std::time::Instant::now());
            stop.stop();
        })
    };
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    let returned = std::time::Instant::now();
    stopper.join().unwrap();
    assert!(result.is_ok(), "{result:?}");
    let took = returned - asked.lock().unwrap().expect("stop asked");
    // PTT off and two read-backs, each a full request timeout.
    let bound = cat_server::broker::DEFAULT_REQUEST_TIMEOUT * 3 + Duration::from_secs(2);
    assert!(took < bound, "the stop took {took:?}, over {bound:?}");
    let log = line.log.lock().unwrap().clone();
    let off = log.iter().rposition(|c| c == "TX0;").expect("a PTT off was sent");
    assert_eq!(log[off + 1..], ["TX;", "TX;"], "{log:?}");
    assert!(line.dropped.load(Ordering::SeqCst), "the port outlived the server");
}

/// The same with a console attached and the pump polling the radio, as a
/// server with consoles runs: the stop first waits out the poll already in
/// flight, then the PTT off and both read-backs, then the console join.
/// Four request timeouts and the join; a CW send still being settled
/// would add up to `CW_SHUTDOWN_TIMEOUT` on top (none here).
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_polled_server_whose_radio_is_off_stops_within_its_bound() {
    use last_word::*;

    /// A console radio that polls `TX;` through the broker.
    struct Poller(cat_server::BrokerCatSession);
    #[async_trait(?Send)]
    impl NativeRadio for Poller {
        async fn state(&mut self) -> Option<RadioState> {
            let mut reply = Vec::new();
            cat_transport_core::CatSession::execute(&mut self.0, b"TX;", &mut reply)
                .await
                .ok()?;
            None
        }
        async fn apply(&mut self, _command: &Command) -> Result<(), String> {
            Err("not in this test".into())
        }
    }

    let (console, rigctl) = (free_port(), free_port());
    let line = Arc::new(Line::default());
    let stop = crate::StopHandle::default();
    let config = crate::ServerConfig {
        native_port: Some(console),
        ..config(rigctl, stop.clone())
    };
    // Switched off once the first poll is on its way: a request is in
    // flight when the stop comes.
    let asked = Arc::new(std::sync::Mutex::new(None));
    let stopper = {
        let (stop, asked, line) = (stop.clone(), Arc::clone(&asked), Arc::clone(&line));
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let console = loop {
                match std::net::TcpStream::connect(("127.0.0.1", console)) {
                    Ok(c) => break c,
                    Err(e) => assert!(std::time::Instant::now() < deadline, "console port: {e}"),
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            {
                let mut log = line.log.lock().unwrap();
                log.clear();
                line.off.store(true, Ordering::SeqCst);
            }
            while line.log.lock().unwrap().is_empty() {
                assert!(std::time::Instant::now() < deadline, "the pump never polled");
                std::thread::sleep(Duration::from_millis(10));
            }
            // Past the start of the first poll's wait.
            std::thread::sleep(Duration::from_millis(100));
            *asked.lock().unwrap() = Some(std::time::Instant::now());
            stop.stop();
            console
        })
    };
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config,
        Talker,
        Poller,
        Some(NativeShared::new(&CW_RADIO)),
    )
    .await;
    let returned = std::time::Instant::now();
    let _console = stopper.join().unwrap();
    assert!(result.is_ok(), "{result:?}");
    let took = returned - asked.lock().unwrap().expect("stop asked");
    // The poll in flight, PTT off, two read-backs; the console join (2 s at
    // most); a margin.
    let bound = cat_server::broker::DEFAULT_REQUEST_TIMEOUT * 4 + Duration::from_secs(2 + 2);
    assert!(took < bound, "the stop took {took:?}, over {bound:?}");
    let log = line.log.lock().unwrap().clone();
    let off = log.iter().rposition(|c| c == "TX0;").expect("a PTT off was sent");
    assert_eq!(log[off + 1..], ["TX;", "TX;"], "{log:?}");
    assert!(line.dropped.load(Ordering::SeqCst), "the port outlived the server");
}

/// A server with nothing to serve is refused before it starts anything:
/// its radio's session is dropped (the port closed) by the time the error
/// is returned, not held by a broker left running.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_server_with_nothing_to_serve_starts_nothing() {
    use last_word::*;
    let line = Arc::new(Line::default());
    let config = crate::ServerConfig {
        rigctl_port: None,
        ..config(0, crate::StopHandle::default())
    };
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config,
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(
        matches!(&result, Err(e) if e.to_string().starts_with("server mode requires")),
        "{result:?}"
    );
    assert!(line.dropped.load(Ordering::SeqCst), "the session outlived the refusal");
    assert!(line.log.lock().unwrap().is_empty(), "nothing reached the radio");
}

/// A listener that can't bind (its port taken) fails the server, and the
/// ports it had already bound are free when the error is returned, on
/// io_uring too, where closing a socket needs the runtime to turn.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "uring", timer_enabled = true)]
async fn a_bind_failure_releases_the_ports_already_bound_on_io_uring() {
    use last_word::*;
    let (raw, rigctl) = (free_port(), free_port());
    let taken = std::net::TcpListener::bind(("0.0.0.0", rigctl)).unwrap();
    let line = Arc::new(Line::default());
    let config = crate::ServerConfig {
        raw_tcp_port: Some(raw),
        ..config(rigctl, crate::StopHandle::default())
    };
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config,
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(
        matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::AddrInUse),
        "{result:?}"
    );
    if let Err(e) = std::net::TcpListener::bind(("0.0.0.0", raw)) {
        panic!("the raw CAT port is still bound after the failure: {e}");
    }
    assert!(line.dropped.load(Ordering::SeqCst), "the session outlived the failure");
    drop(taken);
}

/// Raw CAT and rigctl connections still open when a stop is asked for can't
/// key the radio while the server ends: the frames are refused (or the
/// connection is already closed), and the radio never sees them.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn open_connections_cannot_key_the_radio_once_a_stop_is_asked_for() {
    use last_word::*;
    use std::io::{Read, Write};
    let (raw, rigctl, line, stop) = (
        free_port(),
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    let config = crate::ServerConfig {
        raw_tcp_port: Some(raw),
        ..config(rigctl, stop.clone())
    };
    let client = {
        let (stop, line) = (stop.clone(), Arc::clone(&line));
        std::thread::spawn(move || {
            // Stopped on every way out, so a failure here fails the test
            // instead of leaving the server waiting.
            struct StopOnExit(crate::StopHandle);
            impl Drop for StopOnExit {
                fn drop(&mut self) {
                    self.0.stop();
                }
            }
            let _stopper = StopOnExit(stop.clone());
            let connect = |port: u16| {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                loop {
                    match std::net::TcpStream::connect(("127.0.0.1", port)) {
                        Ok(c) => break c,
                        Err(e) => assert!(std::time::Instant::now() < deadline, "port {port}: {e}"),
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            };
            let (mut raw_conn, mut rig_conn) = (connect(raw), connect(rigctl));
            for c in [&raw_conn, &rig_conn] {
                c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            }
            // Raw CAT frames go with their length in front.
            let framed = |frame: &[u8]| {
                let len = u32::try_from(frame.len()).unwrap();
                [&len.to_be_bytes()[..], frame].concat()
            };
            // Both reach the radio while the server serves.
            let mut buf = [0u8; 128];
            raw_conn.write_all(&framed(b"TX;")).unwrap();
            let n = raw_conn.read(&mut buf).unwrap();
            assert!(buf[..n].ends_with(b"TX0;"), "raw CAT before the stop: {:?}", &buf[..n]);
            rig_conn.write_all(b"t\n").unwrap();
            let n = rig_conn.read(&mut buf).unwrap();
            assert!(n > 0, "rigctl before the stop");
            line.log.lock().unwrap().clear();

            // Then the stop, and straight away a key-down on each.
            stop.stop();
            let _ = raw_conn.write_all(&framed(b"TX1;"));
            let _ = rig_conn.write_all(b"T 1\n");
            for c in [&mut raw_conn, &mut rig_conn] {
                let _ = c.read(&mut buf);
            }
        })
    };
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config,
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    let client = client.join();
    assert!(result.is_ok(), "{result:?}");
    client.expect("the client");
    let log = line.log.lock().unwrap().clone();
    assert!(
        !log.iter().any(|c| c == "TX1;"),
        "a connection open across the stop keyed the radio: {log:?}"
    );
}

/// The bounded last word: with the radio switched off, PTT off and both
/// read-backs each wait 0.5 s, not a request timeout.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_stop_with_a_short_last_word_ends_quickly_on_a_radio_that_is_off() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    line.off.store(true, Ordering::SeqCst);
    let asked = Arc::new(std::sync::Mutex::new(None));
    let stopper = {
        let (stop, asked) = (stop.clone(), Arc::clone(&asked));
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
                assert!(std::time::Instant::now() < deadline, "rigctl port never answered");
                std::thread::sleep(Duration::from_millis(10));
            }
            *asked.lock().unwrap() = Some(std::time::Instant::now());
            stop.stop_with_last_word_timeout(Duration::from_millis(500));
        })
    };
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    let returned = std::time::Instant::now();
    stopper.join().unwrap();
    assert!(result.is_ok(), "{result:?}");
    let took = returned - asked.lock().unwrap().expect("stop asked");
    assert!(took < Duration::from_secs(2), "the stop took {took:?}");
    let log = line.log.lock().unwrap().clone();
    let off = log.iter().rposition(|c| c == "TX0;").expect("a PTT off was sent");
    assert_eq!(log[off + 1..], ["TX;", "TX;"], "both read-backs still tried: {log:?}");
}

/// The bounded last word keeps its check: a radio that answers, and still
/// reads as transmitting after the PTT off, is sent PTT off again.
#[cfg(target_os = "linux")]
#[monoio::test(driver = "legacy", timer_enabled = true)]
async fn a_short_last_word_still_unkeys_a_radio_that_stays_keyed() {
    use last_word::*;
    let (port, line, stop) = (
        free_port(),
        Arc::new(Line::default()),
        crate::StopHandle::default(),
    );
    line.ignore_offs.store(1, Ordering::SeqCst);
    let short = {
        let stop = stop.clone();
        move || stop.stop_with_last_word_timeout(Duration::from_millis(500))
    };
    let client = key_then(port, Arc::clone(&line), short);
    let result = crate::run_with_native(
        Radio(Arc::clone(&line)),
        &TABLE,
        config(port, stop),
        Talker,
        |_session| Idle,
        None,
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(client.join().unwrap(), Ok(()), "the client");
    let log = line.log.lock().unwrap().clone();
    assert!(!line.keyed.load(Ordering::SeqCst), "left transmitting: {log:?}");
    assert_eq!(log.iter().filter(|c| *c == "TX0;").count(), 2, "{log:?}");
}
