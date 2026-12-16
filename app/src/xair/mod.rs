//! A Behringer X Air (XR12/XR16/XR18/X18) or Midas MR mixer on the LAN, over
//! OSC (UDP 10024). Optional and off by default. `addr` holds every address
//! and value map (none confirmed on hardware yet), `conn` the connection
//! task, `fake` a fake mixer for tests.

pub mod addr;
pub mod apply;
pub mod check;
pub mod conn;
#[cfg(test)]
pub mod fake;
pub mod models;
pub mod osc;
pub mod settings;
#[cfg(test)]
mod tests;

use std::net::SocketAddr;
use std::time::Duration;

use serde::Serialize;
use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

pub use conn::{ConnState, Mixer, MixerStatus, Timing};
pub use settings::MixerSettings;

use osc::Msg;

/// A mixer that answered discovery.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub ip: String,
    pub name: String,
    pub model: String,
    pub firmware: String,
}

/// Broadcasts `/xinfo` on the LAN and collects answers for `wait`.
pub async fn discover(wait: Duration) -> std::io::Result<Vec<Found>> {
    discover_at(([255, 255, 255, 255], addr::PORT).into(), wait).await
}

/// Sends `/xinfo` to `target` (a broadcast address, or one mixer) and collects
/// answers for `wait`, one per address.
pub async fn discover_at(target: SocketAddr, wait: Duration) -> std::io::Result<Vec<Found>> {
    let sock = UdpSocket::bind(("0.0.0.0", 0)).await?;
    sock.set_broadcast(true)?;
    sock.send_to(&osc::encode(&Msg::get(addr::XINFO)), target).await?;
    let deadline = Instant::now() + wait;
    let mut found: Vec<Found> = Vec::new();
    let mut buf = vec![0u8; 65536];
    while let Ok(got) = timeout_at(deadline, sock.recv_from(&mut buf)).await {
        let Ok((n, from)) = got else { continue };
        for msg in osc::decode(&buf[..n]).into_iter().filter(|m| m.addr == addr::XINFO) {
            let ip = from.ip().to_string();
            if found.iter().any(|f| f.ip == ip) {
                continue;
            }
            let arg = |i| msg.string(i).unwrap_or_default().to_string();
            found.push(Found { ip, name: arg(1), model: arg(2), firmware: arg(3) });
        }
    }
    Ok(found)
}
