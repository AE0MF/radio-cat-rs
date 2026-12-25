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

//! The end of a server, shared by the blocking thread-per-connection
//! listeners ([`crate::tcp_windows`], [`crate::udp_windows`], and
//! `cat-rigctl`'s Windows rigctl listener) and their connection threads.
//!
//! The Linux listeners are `monoio` tasks that end when their runtime's
//! server ends; these are OS threads blocked in `accept`, `recv_from` or a
//! connection's `read`, which nothing ends from outside. A [`Shutdown`]
//! does: its listeners look at it every [`POLL`], and [`Shutdown::trigger`]
//! shuts down every connection registered with [`Shutdown::watch`], so its
//! client sees the connection close rather than silence. A thread blocked
//! reading one returns at once on Linux; Windows does not end a blocked
//! receive on shutdown, so there it returns when the client closes its end
//! (which a client seeing the close does). Either way the server's broker
//! is gone by then, so what it reads reaches nothing.
//!
//! Like the rest of these modules it is plain `std` and compiles (and is
//! tested) on every platform.

use std::collections::HashMap;
use std::net::{Shutdown as Both, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often a listener thread looks for the end of the server.
pub const POLL: Duration = Duration::from_millis(10);

/// The end of a server. Cheap to clone; every clone is the same stop.
#[derive(Clone, Default)]
pub struct Shutdown(Arc<Inner>);

#[derive(Default)]
struct Inner {
    set: AtomicBool,
    /// The open connections, by a key of their own, closed by `trigger`.
    open: Mutex<(u64, HashMap<u64, TcpStream>)>,
}

impl Shutdown {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the server has been told to end.
    pub fn is_set(&self) -> bool {
        self.0.set.load(Ordering::SeqCst)
    }

    /// End the server: listeners stop at their next look, and every
    /// connection being watched is shut down both ways now (see the module
    /// doc for when a thread blocked reading one returns).
    pub fn trigger(&self) {
        let mut open = self.0.open.lock().unwrap_or_else(|e| e.into_inner());
        self.0.set.store(true, Ordering::SeqCst);
        for (_, stream) in open.1.drain() {
            let _ = stream.shutdown(Both::Both);
        }
    }

    /// Close `stream` when the server ends, for as long as the returned
    /// guard lives (drop it when the connection ends). `None`, with
    /// `stream` already closed, if the server has ended or the stream
    /// can't be watched: a connection nothing could close is not served.
    pub fn watch(&self, stream: &TcpStream) -> Option<Watched> {
        let mut open = self.0.open.lock().unwrap_or_else(|e| e.into_inner());
        // Checked under the lock `trigger` sets it under, so a connection
        // is either closed by `trigger` or refused here, never missed.
        let copy = match stream.try_clone() {
            Ok(copy) if !self.is_set() => copy,
            _ => {
                let _ = stream.shutdown(Both::Both);
                return None;
            }
        };
        let key = open.0;
        open.0 = open.0.wrapping_add(1);
        open.1.insert(key, copy);
        Some(Watched {
            stop: self.clone(),
            key,
        })
    }

    #[cfg(test)]
    fn watching(&self) -> usize {
        self.0.open.lock().unwrap().1.len()
    }
}

/// For tests: `thread`'s result, or a panic naming `what` if it has not
/// ended within `limit` -- so a stop that does not stop fails its test by
/// name instead of hanging it. The thread is left running on failure.
#[cfg(test)]
pub(crate) fn join_within<T: Send + 'static>(
    thread: std::thread::JoinHandle<T>,
    limit: Duration,
    what: &str,
) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(thread.join());
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(value)) => value,
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        Err(_) => panic!("{what} did not end within {limit:?}"),
    }
}

/// A connection [`Shutdown::watch`] closes at the end of the server; it is
/// forgotten when this is dropped.
pub struct Watched {
    stop: Shutdown,
    key: u64,
}

impl Drop for Watched {
    fn drop(&mut self) {
        let mut open = self.stop.0.open.lock().unwrap_or_else(|e| e.into_inner());
        open.1.remove(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;
    use std::time::Instant;

    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, server)
    }

    #[test]
    fn trigger_closes_a_connection_and_its_reader_ends() {
        let stop = Shutdown::new();
        let (mut client, mut server) = pair();
        let guard = stop.watch(&server).unwrap();
        let reader = thread::spawn(move || {
            let _guard = guard;
            let mut b = [0u8; 1];
            server.read(&mut b)
        });
        thread::sleep(Duration::from_millis(50));
        assert!(!reader.is_finished(), "blocked until the end of the server");
        stop.trigger();
        assert!(stop.is_set());
        // The client sees the close at once, not silence.
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut b = [0u8; 1];
        let seen = client.read(&mut b);
        assert!(
            matches!(seen, Ok(0) | Err(_)),
            "closed, not silent: {seen:?}"
        );
        if let Err(e) = &seen {
            assert!(
                !matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ),
                "the client waited out its timeout: {e:?}"
            );
        }
        // And the server's reader ends: at once on Linux, on Windows when
        // the client, having seen the close, closes its end.
        let t = Instant::now();
        drop(client);
        let r = join_within(reader, Duration::from_secs(5), "the reader");
        assert!(matches!(r, Ok(0) | Err(_)), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }

    #[test]
    fn a_connection_after_the_end_is_closed_and_refused() {
        let stop = Shutdown::new();
        stop.trigger();
        let (mut client, server) = pair();
        assert!(stop.watch(&server).is_none());
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut b = [0u8; 1];
        assert!(matches!(client.read(&mut b), Ok(0) | Err(_)));
    }

    #[test]
    fn a_finished_connection_is_forgotten() {
        let stop = Shutdown::new();
        let (_c1, s1) = pair();
        let (_c2, s2) = pair();
        let g1 = stop.watch(&s1).unwrap();
        let g2 = stop.watch(&s2).unwrap();
        assert_eq!(stop.watching(), 2);
        drop(g1);
        assert_eq!(stop.watching(), 1);
        drop(g2);
        assert_eq!(stop.watching(), 0);
    }
}
