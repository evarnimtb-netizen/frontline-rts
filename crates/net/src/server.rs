//! The relay on a real socket (S2 "Threads"): one thread owns the socket
//! and the [`Relay`], both inside the host's game and in the
//! `frontline-relay` binary. Whoever starts it only reads a status
//! snapshot, so a frame hitch on the host stalls nobody.
//!
//! Deadlines: the thread sleeps in `recv` until 1 ms before the next turn
//! closes, then spins. Windows timers tick at 15.6 ms unless a process
//! calls `timeBeginPeriod(1)`, which needs `unsafe` FFI this workspace
//! forbids; there the relay spins for the last 16 ms of each period
//! instead (about half a core). S2 ships no Windows game build; this only
//! matters for a Windows-hosted `frontline-relay`.

use std::io::{self, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::relay::{Relay, RelayConfig, RelayStatus};
use crate::rng::TokenSource;
use crate::transport::{MAX_DRAIN, RECV_BUF, Transport, UdpTransport};

/// Sleep no closer than this to a turn deadline; spin after.
const SPIN_MARGIN_US: u64 = if cfg!(windows) { 16_000 } else { 1_000 };
/// Longest sleep, so control resends and timeouts run on time.
const MAX_SLEEP_US: u64 = 5_000;
/// How long a stopping relay waits for its `Bye(Shutdown)` acks.
const SHUTDOWN_US: u64 = 500_000;

/// Where the loop writes its JSON-lines log.
pub type LogSink = Box<dyn Write + Send>;

/// Runs `relay` on `sock` until `stop` is set (then it sends every player
/// `Bye(Shutdown)` and waits briefly for the acks), or (with
/// `exit_when_finished`) until the match ended and the goodbyes went out.
/// `clock` is the relay clock (µs since some origin).
pub fn run_relay(
    relay: &mut Relay,
    sock: &mut impl Transport,
    stop: &AtomicBool,
    clock: impl Fn() -> u64,
    mut log: Option<&mut LogSink>,
    status: Option<&Mutex<RelayStatus>>,
    exit_when_finished: bool,
) -> io::Result<()> {
    let mut buf = vec![0u8; RECV_BUF];
    let mut status_at = 0u64;
    let mut stop_at: Option<u64> = None;
    loop {
        // On stop, say `Bye(Shutdown)` to everyone still here and give
        // the acks up to half a second.
        if stop.load(Ordering::Relaxed) && stop_at.is_none() {
            let now = clock();
            relay.shutdown(now);
            stop_at = Some(now);
        }
        if let Some(t) = stop_at {
            let now = clock();
            if relay.is_finished(now) || now.saturating_sub(t) > SHUTDOWN_US {
                break;
            }
        }
        let now = clock();
        let until = relay
            .next_deadline()
            .map_or(MAX_SLEEP_US, |d| d.saturating_sub(now))
            .min(MAX_SLEEP_US);
        let first = if until > SPIN_MARGIN_US {
            sock.recv_wait(&mut buf, Duration::from_micros(until - SPIN_MARGIN_US))?
        } else {
            std::hint::spin_loop();
            sock.recv_from(&mut buf)?
        };
        if let Some(first) = first {
            drain_burst(relay, sock, &mut buf, first, &clock)?;
        }
        let now = clock();
        relay.poll(now);
        for (to, bytes) in relay.drain_out() {
            // A send error is one lost datagram (an unreachable peer); the
            // protocol resends what matters.
            let _ = sock.send_to(&bytes, to);
        }
        if let Some(w) = log.as_deref_mut() {
            for rec in relay.drain_log() {
                if let Ok(line) = serde_json::to_string(&rec) {
                    let _ = writeln!(w, "{line}");
                }
            }
        } else {
            relay.drain_log().for_each(drop);
        }
        if let Some(s) = status
            && now.saturating_sub(status_at) >= 100_000
        {
            status_at = now;
            if let Ok(mut g) = s.lock() {
                *g = relay.status(now);
            }
        }
        if exit_when_finished && relay.is_finished(now) {
            break;
        }
    }
    if let Some(w) = log {
        let _ = w.flush();
    }
    Ok(())
}

/// Hands `first` and then up to `MAX_DRAIN - 1` more waiting datagrams to
/// the relay, so a flood cannot keep the loop from closing turns and
/// resending. Returns how many datagrams it handled.
fn drain_burst(
    relay: &mut Relay,
    sock: &mut impl Transport,
    buf: &mut [u8],
    first: (usize, SocketAddr),
    clock: &impl Fn() -> u64,
) -> io::Result<usize> {
    let (n, from) = first;
    relay.on_datagram(from, &buf[..n], clock());
    let mut handled = 1;
    while handled < MAX_DRAIN {
        let Some((n, from)) = sock.recv_from(buf)? else {
            break;
        };
        relay.on_datagram(from, &buf[..n], clock());
        handled += 1;
    }
    Ok(handled)
}

/// A relay on its own thread (the host's in-game relay).
pub struct RelayServer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<io::Result<()>>>,
    status: Arc<Mutex<RelayStatus>>,
    addr: SocketAddr,
}

impl RelayServer {
    /// Binds `bind` and starts the relay thread. The thread ends when the
    /// match is over (every player left) or on [`RelayServer::stop`].
    pub fn spawn(
        cfg: RelayConfig,
        bind: SocketAddr,
        log: Option<LogSink>,
    ) -> io::Result<RelayServer> {
        RelayServer::spawn_with(cfg, bind, log, true)
    }

    /// Like [`RelayServer::spawn`]; `log_turns` puts every non-empty closed
    /// turn in the log (the bulk of it).
    pub fn spawn_with(
        cfg: RelayConfig,
        bind: SocketAddr,
        log: Option<LogSink>,
        log_turns: bool,
    ) -> io::Result<RelayServer> {
        let mut sock = UdpTransport::bind(bind)?;
        let addr = sock.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(RelayStatus::default()));
        let thread = {
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            std::thread::Builder::new()
                .name("frontline-relay".into())
                .spawn(move || {
                    let mut relay = Relay::new(cfg, TokenSource::os());
                    relay.set_log_turns(log_turns);
                    let origin = Instant::now();
                    let clock = move || origin.elapsed().as_micros() as u64;
                    let mut log = log;
                    run_relay(
                        &mut relay,
                        &mut sock,
                        &stop,
                        clock,
                        log.as_mut(),
                        Some(&status),
                        true,
                    )
                })?
        };
        Ok(RelayServer {
            stop,
            thread: Some(thread),
            status,
            addr,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// The newest status snapshot (refreshed every 100 ms).
    pub fn status(&self) -> RelayStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for RelayServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    /// A socket that always has another datagram waiting.
    struct Flood {
        served: usize,
        /// Loop passes begin with `recv_wait`.
        passes: Rc<Cell<usize>>,
        stop: Arc<AtomicBool>,
        stop_after: usize,
    }

    impl Transport for Flood {
        fn send_to(&mut self, _: &[u8], _: SocketAddr) -> io::Result<()> {
            Ok(())
        }
        fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>> {
            if self.stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            self.served += 1;
            if self.served >= self.stop_after {
                self.stop.store(true, Ordering::Relaxed);
            }
            buf[..4].copy_from_slice(b"junk");
            Ok(Some((4, "127.0.0.1:9".parse().unwrap())))
        }
        fn recv_wait(
            &mut self,
            buf: &mut [u8],
            _: Duration,
        ) -> io::Result<Option<(usize, SocketAddr)>> {
            self.passes.set(self.passes.get() + 1);
            self.recv_from(buf)
        }
        fn local_addr(&self) -> io::Result<SocketAddr> {
            Ok("127.0.0.1:1".parse().unwrap())
        }
    }

    #[test]
    fn a_flood_does_not_starve_the_relay_clock() {
        // One burst handles at most MAX_DRAIN datagrams, then returns to
        // the loop's poll, however many are still waiting. (The loop's
        // first receive is `recv_wait` or `recv_from` depending on the
        // platform's spin margin, so the burst is tested directly.)
        let passes = Rc::new(Cell::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let mut sock = Flood {
            served: 0,
            passes: Rc::clone(&passes),
            stop: Arc::clone(&stop),
            stop_after: 10 * MAX_DRAIN,
        };
        let mut relay = Relay::new(RelayConfig::default(), TokenSource::os());
        let mut buf = vec![0u8; RECV_BUF];
        let first = sock.recv_from(&mut buf).unwrap().unwrap();
        let handled = drain_burst(&mut relay, &mut sock, &mut buf, first, &|| 0).unwrap();
        assert_eq!(handled, MAX_DRAIN);
        assert_eq!(sock.served, MAX_DRAIN);
        // The whole loop still ends once the flood stops.
        run_relay(&mut relay, &mut sock, &stop, || 0, None, None, true).unwrap();
        assert!(sock.served >= 10 * MAX_DRAIN);
    }
}
