//! The local ports of one game-server session.
//!
//! Settings holds the preferred port of each service. When another program has it, the session
//! moves to the next ports up, and then to any port Windows offers. The choice lasts for that
//! session only: the next start tries the preferred ports first again.

use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use crate::error::LauncherError;
use crate::settings::LauncherConfig;

/// How many ports after the preferred one are tried before Windows picks one.
const NEARBY: u16 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPorts {
    pub tcp: u16,
    pub http: u16,
    pub broker: u16,
}

impl SessionPorts {
    pub fn preferred(cfg: &LauncherConfig) -> Self {
        Self {
            tcp: cfg.tcp_port,
            http: cfg.http_port,
            broker: cfg.broker_port,
        }
    }

    pub fn apply_to(self, cfg: &mut LauncherConfig) {
        cfg.tcp_port = self.tcp;
        cfg.http_port = self.http;
        cfg.broker_port = self.broker;
    }
}

/// Ports kept open until the program that needs them starts, so nothing else takes them while the
/// save is being prepared.
#[derive(Debug)]
pub struct HeldPorts {
    pub ports: SessionPorts,
    /// The game port and the broker port. The broker starts both.
    pub server: [TcpListener; 2],
    pub dispatch: TcpListener,
    /// One line for the log per port that is not the preferred one.
    pub moved: Vec<String>,
}

/// Windows lets a program open `127.0.0.1:port` while another one listens on that port for all
/// addresses, and then takes its local connections away. So a port that answers counts as taken.
fn answers(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    port != 0 && TcpStream::connect_timeout(&addr, Duration::from_millis(30)).is_ok()
}

fn hold(port: u16) -> io::Result<(u16, TcpListener)> {
    if answers(port) {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another program answers on it",
        ));
    }
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    Ok((listener.local_addr()?.port(), listener))
}

pub fn hold_session_ports(preferred: SessionPorts) -> Result<HeldPorts, LauncherError> {
    let wanted = [
        (preferred.tcp, "TCP game"),
        (preferred.http, "HTTP dispatch"),
        (preferred.broker, "HTTP broker"),
    ];
    // Every service gets its own preferred port before another one may move onto it.
    let first = wanted.map(|(port, _)| hold(port));
    let mut moved = Vec::new();
    let mut held = Vec::new();
    for ((port, label), first) in wanted.into_iter().zip(first) {
        let busy = match first {
            Ok(own) => {
                held.push(own);
                continue;
            }
            Err(err) => err,
        };
        let other = (1..=NEARBY)
            .filter_map(|step| port.checked_add(step))
            .find_map(|next| hold(next).ok())
            .or_else(|| hold(0).ok())
            .ok_or_else(|| {
                LauncherError::ProcessFailed(format!(
                    "Port 127.0.0.1:{port} ({label}) is already in use: {busy}"
                ))
            })?;
        moved.push(format!(
            "Port {port} ({label}) is not available ({busy}). This session uses port {}.",
            other.0
        ));
        held.push(other);
    }
    let [(tcp, game), (http, dispatch), (broker, broker_hold)] =
        <[_; 3]>::try_from(held).expect("one port per service");
    Ok(HeldPorts {
        ports: SessionPorts { tcp, http, broker },
        server: [game, broker_hold],
        dispatch,
        moved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three ports with free ones after them, far from what other tests take from Windows.
    fn block(start: u16) -> SessionPorts {
        let free = |port: u16| (port..port + 60).all(|p| hold(p).is_ok());
        let base = (start..start + 4000)
            .step_by(100)
            .find(|&port| free(port))
            .expect("a free block of ports");
        SessionPorts {
            tcp: base,
            http: base + 30,
            broker: base + 32,
        }
    }

    #[test]
    fn free_preferred_ports_are_used_as_they_are() {
        let want = block(21000);
        let held = hold_session_ports(want).expect("hold");
        assert_eq!(held.ports, want);
        assert!(held.moved.is_empty());
        for port in [want.tcp, want.http, want.broker] {
            assert!(
                hold(port).is_err(),
                "{port} is kept until the server starts"
            );
        }
        drop(held);
        for port in [want.tcp, want.http, want.broker] {
            assert!(hold(port).is_ok(), "{port} is free for the server");
        }
    }

    #[test]
    fn only_the_busy_port_moves_and_never_onto_another_preferred_port() {
        let want = block(26000);
        // `http` may not take `broker`, which is free and only two ports away.
        let _busy = [want.http, want.http + 1].map(|port| hold(port).unwrap());
        let held = hold_session_ports(want).expect("hold");
        assert_eq!(held.ports.tcp, want.tcp);
        assert_eq!(held.ports.broker, want.broker);
        assert_eq!(held.ports.http, want.http + 3);
        assert_eq!(held.moved.len(), 1);
        assert!(held.moved[0].contains(&want.http.to_string()));
    }

    #[test]
    fn a_program_that_listens_on_all_addresses_keeps_its_port() {
        let want = block(41000);
        let _busy = TcpListener::bind(("0.0.0.0", want.tcp)).unwrap();
        let held = hold_session_ports(want).expect("hold");
        assert_eq!(held.ports.tcp, want.tcp + 1);
    }

    #[test]
    fn windows_picks_a_port_when_all_nearby_ones_are_busy() {
        let want = block(31000);
        let _busy: Vec<_> = (want.tcp..=want.tcp + NEARBY)
            .map(|port| hold(port).unwrap())
            .collect();
        let held = hold_session_ports(want).expect("hold");
        assert!(!(want.tcp..=want.tcp + NEARBY).contains(&held.ports.tcp));
        assert!(held.ports.tcp >= 1024);
    }

    #[test]
    fn the_last_port_number_has_no_next_one_and_still_works() {
        let Ok(_busy) = hold(u16::MAX) else { return };
        let mut want = block(36000);
        want.broker = u16::MAX;
        assert_ne!(
            hold_session_ports(want).expect("hold").ports.broker,
            u16::MAX
        );
    }
}
