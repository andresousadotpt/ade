//! What the agents use of this computer, and the ports that programs listen on. For the page of a
//! server. `docs/servers.md` is the contract.
//!
//! Only programs of the same user count, because the system says nothing about the others.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::agents::lock;
use crate::describe::visible_line;

const MAX_PORTS: usize = 200;

/// The sessions whose agent runs, with its process.
#[derive(Default)]
pub struct Running(Mutex<HashMap<String, i32>>);

/// An agent runs as long as this is there.
pub struct Runs {
    running: Arc<Running>,
    session: String,
    process: i32,
}

impl Running {
    pub fn add(self: &Arc<Self>, session: &str, process: i32) -> Runs {
        lock(&self.0).insert(session.to_owned(), process);
        Runs {
            running: Arc::clone(self),
            session: session.to_owned(),
            process,
        }
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        let mut running = lock(&self.running.0);
        // The next one can be there already.
        if running.get(&self.session) == Some(&self.process) {
            running.remove(&self.session);
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Processes {
    /// The memory of each agent with everything that it started, in bytes. What two programs share
    /// counts for both.
    sessions: BTreeMap<String, u64>,
    ports: Vec<Port>,
    /// There were more.
    more: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Port {
    port: u16,
    /// Programs on other computers can come in, if nothing in between stops them.
    open: bool,
    program: String,
    /// The session whose agent started the program.
    session: Option<String>,
    /// The server of ADE itself.
    own: bool,
}

/// Looks at every process, so not on an async thread.
pub fn read(running: &Running) -> Result<Processes> {
    let mut system = System::new()?;
    let kind = ProcessRefreshKind::nothing().with_memory().without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, process) in system.processes() {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let mut sessions = BTreeMap::new();
    let mut session_of = HashMap::new();
    for (session, leader) in lock(&running.0).clone() {
        let mut used = 0;
        let mut open = vec![Pid::from_u32(leader.unsigned_abs())];
        while let Some(pid) = open.pop() {
            // A process never belongs to two sessions, and a circle would never end.
            if session_of.contains_key(&pid) {
                continue;
            }
            let Some(process) = system.process(pid) else {
                continue;
            };
            used += process.memory();
            session_of.insert(pid, session.clone());
            open.extend(children.get(&pid).into_iter().flatten());
        }
        sessions.insert(session, used);
    }

    // A program that listens in two ways, such as with IPv4 and IPv6, is there once.
    let mut ports: BTreeMap<(u16, Pid), bool> = BTreeMap::new();
    for (pid, address, port) in listening() {
        *ports.entry((port, pid)).or_default() |= !is_loopback(address);
    }
    let own = std::process::id();
    let more = ports.len() > MAX_PORTS;
    let ports = ports
        .into_iter()
        .take(MAX_PORTS)
        .map(|((port, pid), open)| {
            let name = system.process(pid).map(|process| process.name());
            Port {
                port,
                open,
                program: visible_line(&name.unwrap_or_default().to_string_lossy()).into_owned(),
                session: session_of.get(&pid).cloned(),
                own: pid.as_u32() == own,
            }
        });
    Ok(Processes {
        sessions,
        ports: ports.collect(),
        more,
    })
}

fn is_loopback(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_loopback(),
        IpAddr::V6(address) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|address| address.is_loopback())
        }
    }
}

type Listening = (Pid, IpAddr, u16);

#[cfg(target_os = "linux")]
fn listening() -> Vec<Listening> {
    use std::fs;

    let mut sockets = HashMap::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        // Without IPv6, there is no second file.
        let text = fs::read_to_string(file).unwrap_or_default();
        sockets.extend(text.lines().filter_map(read_socket));
    }
    let mut found = Vec::new();
    for process in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = process.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        // Those of other users can't be read.
        for file in fs::read_dir(process.path().join("fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(target) = fs::read_link(file.path()) else {
                continue;
            };
            let socket = target.to_str().and_then(|target| {
                let inode = target.strip_prefix("socket:[")?.strip_suffix(']')?;
                sockets.get(&inode.parse::<u64>().ok()?)
            });
            if let Some((address, port)) = socket {
                found.push((Pid::from_u32(pid), *address, *port));
            }
        }
    }
    found
}

/// One line of `/proc/net/tcp`, when the socket listens.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn read_socket(line: &str) -> Option<(u64, (IpAddr, u16))> {
    let parts: Vec<_> = line.split_ascii_whitespace().collect();
    if *parts.get(3)? != "0A" {
        return None;
    }
    let (address, port) = parts.get(1)?.split_once(':')?;
    // Each group of 4 bytes stands there as one number of this computer.
    let mut bytes = Vec::new();
    for at in (0..address.len()).step_by(8) {
        let group = u32::from_str_radix(address.get(at..at + 8)?, 16).ok()?;
        bytes.extend(group.to_ne_bytes());
    }
    let address = match bytes.len() {
        4 => Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?).into(),
        16 => Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?).into(),
        _ => return None,
    };
    let port = u16::from_str_radix(port, 16).ok()?;
    Some((parts.get(9)?.parse().ok()?, (address, port)))
}

#[cfg(not(target_os = "linux"))]
fn listening() -> Vec<Listening> {
    let user = rustix::process::getuid().as_raw().to_string();
    let said = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-a", "-u", &user, "-Fpn"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    said.map(|said| read_lsof(&String::from_utf8_lossy(&said.stdout)))
        .unwrap_or_default()
}

/// What `lsof -Fpn` prints: a line with `p` for each process, and one with `n` for each address.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn read_lsof(text: &str) -> Vec<Listening> {
    let mut found = Vec::new();
    let mut pid = None;
    for line in text.lines() {
        if let Some(id) = line.strip_prefix('p') {
            pid = id.parse().ok().map(Pid::from_u32);
        } else if let (Some(pid), Some(name)) = (pid, line.strip_prefix('n'))
            && let Some((address, port)) = name.rsplit_once(':')
            && let Ok(port) = port.parse()
        {
            let address = match address.trim_matches(['[', ']']) {
                "*" => Some(Ipv4Addr::UNSPECIFIED.into()),
                // Such as `fe80::1%lo0`.
                address => address.split('%').next().and_then(|a| a.parse().ok()),
            };
            found.extend(address.map(|address| (pid, address, port)));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn a_line_of_linux_should_be_read() {
        let line = |address: &str, state: &str| {
            format!(
                "   0: {address} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  1000        0 4242 1"
            )
        };
        let here = format!("{:08X}:0BB8", u32::from_ne_bytes([127, 0, 0, 1]));
        let found = (4242, (Ipv4Addr::LOCALHOST.into(), 3000));
        assert_eq!(read_socket(&line(&here, "0A")), Some(found));
        assert_eq!(read_socket(&line(&here, "01")), None);
        let all = format!("{}:1F90", "0".repeat(32));
        let found = (4242, (Ipv6Addr::UNSPECIFIED.into(), 8080));
        assert_eq!(read_socket(&line(&all, "0A")), Some(found));
        assert_eq!(read_socket("  sl  local_address rem_address   st"), None);
        assert_eq!(read_socket(&line("xyz:0BB8", "0A")), None);
    }

    #[test]
    fn the_words_of_a_mac_should_be_read() {
        let text = "p71\nf12\nn127.0.0.1:3000\nf13\nn[::1]:3000\np82\nf4\nn*:5173\nn[fe80::1%lo0]:9\nnodd\n";
        let pid = Pid::from_u32;
        let any: IpAddr = Ipv4Addr::UNSPECIFIED.into();
        let found = read_lsof(text);
        assert_eq!(found[0], (pid(71), Ipv4Addr::LOCALHOST.into(), 3000));
        assert_eq!(found[1], (pid(71), Ipv6Addr::LOCALHOST.into(), 3000));
        assert_eq!(found[2], (pid(82), any, 5173));
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn own_ports_and_memory_should_be_found() {
        let here = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = here.local_addr().unwrap().port();
        let running = Arc::new(Running::default());
        let own = i32::try_from(std::process::id()).unwrap();
        let runs = running.add("s1", own);
        let found = read(&running).unwrap();
        let one = found.ports.iter().find(|one| one.port == port).unwrap();
        assert!(one.own && !one.open && !one.program.is_empty());
        assert_eq!(one.session.as_deref(), Some("s1"));
        assert!(found.sessions["s1"] > 1_000_000);
        // Another one of the same session stays when the first one goes.
        let next = running.add("s1", 1);
        drop(runs);
        assert!(lock(&running.0).contains_key("s1"));
        drop(next);
        assert!(read(&running).unwrap().sessions.is_empty());
    }
}
