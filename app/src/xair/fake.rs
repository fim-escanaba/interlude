//! A fake X Air for tests: a UDP task on localhost that answers `/xinfo`,
//! reads and writes an in-memory parameter map, and pushes changes to
//! `/xremote` subscribers like the real mixer (not back to the writer).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::net::UdpSocket;

use super::osc::{self, Msg, OscType};

#[derive(Default)]
struct State {
    params: HashMap<String, OscType>,
    subscribers: Vec<SocketAddr>,
    /// Pretends the cable is pulled: answers nothing.
    silent: bool,
    /// Every write received, in order.
    writes: Vec<Msg>,
    xinfo_count: usize,
}

#[derive(Clone)]
pub struct FakeXair {
    pub addr: SocketAddr,
    sock: Arc<UdpSocket>,
    state: Arc<Mutex<State>>,
}

impl FakeXair {
    pub async fn start(model: &str) -> Self {
        let sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let addr = sock.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let info: Vec<OscType> =
            ["127.0.0.1", &format!("{model}-0A-1B-2C"), model, "1.18"].map(|s| OscType::String(s.to_string())).to_vec();
        let fake = Self { addr, sock: sock.clone(), state: state.clone() };
        tokio::spawn(async move {
            let mut buf = vec![0u8; 65536];
            loop {
                let Ok((n, from)) = sock.recv_from(&mut buf).await else { continue };
                for msg in osc::decode(&buf[..n]) {
                    let replies = {
                        let mut s = state.lock().unwrap();
                        if s.silent {
                            continue;
                        }
                        handle(&mut s, &info, msg, from)
                    };
                    for (to, reply) in replies {
                        let _ = sock.send_to(&osc::encode(&reply), to).await;
                    }
                }
            }
        });
        fake
    }

    /// `host:port` for the settings.
    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    /// Sets a parameter without telling anyone (the mixer's starting state).
    pub fn set(&self, addr: &str, value: OscType) {
        self.state.lock().unwrap().params.insert(addr.into(), value);
    }

    pub fn get(&self, addr: &str) -> Option<OscType> {
        self.state.lock().unwrap().params.get(addr).cloned()
    }

    /// A change made on another client (X Air Edit): stored and pushed to subscribers.
    pub async fn push(&self, addr: &str, value: OscType) {
        let subscribers = {
            let mut s = self.state.lock().unwrap();
            s.params.insert(addr.into(), value.clone());
            s.subscribers.clone()
        };
        let msg = Msg::new(addr, vec![value]);
        for to in subscribers {
            let _ = self.sock.send_to(&osc::encode(&msg), to).await;
        }
    }

    pub fn set_silent(&self, silent: bool) {
        self.state.lock().unwrap().silent = silent;
    }

    pub fn writes(&self) -> Vec<Msg> {
        self.state.lock().unwrap().writes.clone()
    }

    pub fn xinfo_count(&self) -> usize {
        self.state.lock().unwrap().xinfo_count
    }
}

fn handle(s: &mut State, info: &[OscType], msg: Msg, from: SocketAddr) -> Vec<(SocketAddr, Msg)> {
    match msg.addr.as_str() {
        "/xinfo" => {
            s.xinfo_count += 1;
            vec![(from, Msg::new("/xinfo", info.to_vec()))]
        }
        "/xremote" => {
            if !s.subscribers.contains(&from) {
                s.subscribers.push(from);
            }
            Vec::new()
        }
        _ if msg.args.is_empty() => match s.params.get(&msg.addr) {
            // Like the mixer: unknown addresses get no answer.
            None => Vec::new(),
            Some(value) => vec![(from, Msg::new(msg.addr, vec![value.clone()]))],
        },
        _ => {
            s.params.insert(msg.addr.clone(), msg.args[0].clone());
            s.writes.push(msg.clone());
            s.subscribers.iter().filter(|&&to| to != from).map(|&to| (to, msg.clone())).collect()
        }
    }
}
