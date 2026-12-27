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

//! `serve_until` stopping ends its consoles too: each client sees its
//! connection close, and each console is detached from the host, so
//! nothing of a console outlives the server it came in through.

use std::io::Read;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cat_framework::capabilities::RadioCapabilities;
use cat_native::testing::{StubHost, STUB_RADIO};
use cat_native::{serve_until, Command, ConsoleId, RadioHost, RadioState};

/// The stub radio, counting consoles in and out.
#[derive(Default)]
struct Counting {
    attached: AtomicUsize,
    detached: AtomicUsize,
    /// How long detaching a console takes (a host that holds it up).
    detach_takes: Duration,
}

impl RadioHost for Counting {
    fn capabilities(&self) -> &'static RadioCapabilities {
        &STUB_RADIO
    }
    fn state(&self) -> RadioState {
        StubHost::new().state()
    }
    fn apply(&self, _command: &Command) -> Result<(), String> {
        Ok(())
    }
    fn console_attached_as(&self, _id: ConsoleId, _peer: SocketAddr) {
        self.attached.fetch_add(1, Ordering::SeqCst);
    }
    fn console_detached_as(&self, _id: ConsoleId) {
        std::thread::sleep(self.detach_takes);
        self.detached.fetch_add(1, Ordering::SeqCst);
    }
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Reads until the connection ends. `Err` if it is still open, and
/// silent or talking, after `within`.
fn read_to_close(conn: &mut TcpStream, within: Duration) -> Result<(), String> {
    let deadline = Instant::now() + within;
    conn.set_read_timeout(Some(Duration::from_millis(100)))
        .map_err(|e| e.to_string())?;
    let mut buf = [0u8; 4096];
    loop {
        match conn.read(&mut buf) {
            Ok(0) => return Ok(()),
            // Frames sent before the close are drained first.
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Ok(()),
        }
        if Instant::now() > deadline {
            return Err("still open after the stop".into());
        }
    }
}

#[test]
fn a_stop_closes_every_console_and_detaches_it() {
    // Detaching takes a while, so a server that returned without waiting
    // for its consoles would be seen to.
    let host = Arc::new(Counting {
        detach_takes: Duration::from_millis(300),
        ..Counting::default()
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stopped = Arc::new(AtomicBool::new(false));
    let server = {
        let (host, stopped) = (Arc::clone(&host), Arc::clone(&stopped));
        std::thread::spawn(move || serve_until(listener, host, || stopped.load(Ordering::SeqCst)))
    };

    // Two consoles, attached, open and waiting on their handshake.
    let mut consoles: Vec<TcpStream> = (0..2).map(|_| TcpStream::connect(addr).unwrap()).collect();
    wait_for("both consoles attached", || {
        host.attached.load(Ordering::SeqCst) == 2
    });
    for c in &mut consoles {
        c.set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        let mut b = [0u8; 1];
        let r = c.read(&mut b);
        assert!(
            matches!(&r, Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
            "open and waiting before the stop: {r:?}"
        );
    }
    assert_eq!(host.detached.load(Ordering::SeqCst), 0);

    // Then nothing from them: the stop has to end them.
    stopped.store(true, Ordering::SeqCst);
    assert!(server.join().unwrap().is_ok());
    // Detached before the server returned, not some time after.
    assert_eq!(
        host.detached.load(Ordering::SeqCst),
        2,
        "every console detached when serve_until returns"
    );
    for (i, c) in consoles.iter_mut().enumerate() {
        assert_eq!(
            read_to_close(c, Duration::from_secs(3)),
            Ok(()),
            "console {i} after the stop"
        );
    }
    wait_for("both consoles detached", || {
        host.detached.load(Ordering::SeqCst) == 2
    });
    // And the port is free again.
    TcpListener::bind(addr).expect("the port is released");
}

/// A console thread the host holds up past the wait doesn't hold the stop
/// up with it: `serve_until` returns after its bounded wait, saying how
/// many it left behind, with the port released.
#[test]
fn a_console_that_will_not_end_is_left_behind_after_a_bounded_wait() {
    let host = Arc::new(Counting {
        detach_takes: Duration::from_secs(6),
        ..Counting::default()
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stopped = Arc::new(AtomicBool::new(false));
    let server = {
        let (host, stopped) = (Arc::clone(&host), Arc::clone(&stopped));
        std::thread::spawn(move || serve_until(listener, host, || stopped.load(Ordering::SeqCst)))
    };
    let _console = TcpStream::connect(addr).unwrap();
    wait_for("the console attached", || host.attached.load(Ordering::SeqCst) == 1);

    let asked = Instant::now();
    stopped.store(true, Ordering::SeqCst);
    let result = server.join().unwrap();
    let took = asked.elapsed();
    let err = result.expect_err("a console left running is reported");
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
    assert!(err.to_string().starts_with("1 console"), "{err}");
    assert!(
        took >= Duration::from_secs(2) && took < Duration::from_secs(4),
        "waited the bound and no longer: {took:?}"
    );
    assert_eq!(host.detached.load(Ordering::SeqCst), 0, "still detaching");
    TcpListener::bind(addr).expect("the port is released");
}
