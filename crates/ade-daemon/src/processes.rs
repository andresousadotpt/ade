//! What the agents use of this computer, and the ports that programs listen on. For the page of a
//! server. `docs/servers.md` is the contract.
//!
//! Only programs of the same user count, because the system says too little about the others.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use rustix::process::{Signal, kill_process_group};
use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

use crate::agents::lock;
use crate::describe::visible_line;
use crate::log;

const MAX_PORTS: usize = 200;
/// An agent of the last server gets a second to end, looked at this often.
const PAUSE: Duration = Duration::from_millis(50);
const TRIES: usize = 20;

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

/// A process with its start in seconds, because its number can belong to another one later.
pub fn name_of(process: i32) -> Option<String> {
    let started = started(&[process]).remove(&process)?;
    Some(format!("{process} {started}"))
}

/// When these started, as far as they still run.
fn started(processes: &[i32]) -> HashMap<i32, u64> {
    let ids = processes.iter().filter_map(|id| u32::try_from(*id).ok());
    let ids: Vec<_> = ids.map(Pid::from_u32).collect();
    let Ok(mut system) = System::new() else {
        return HashMap::new();
    };
    let what = ProcessRefreshKind::nothing();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&ids), true, what);
    let found = system.processes().values();
    found
        .filter(|process| {
            !matches!(
                process.status(),
                ProcessStatus::Zombie | ProcessStatus::Dead
            )
        })
        .filter_map(|process| {
            Some((
                i32::try_from(process.pid().as_u32()).ok()?,
                process.start_time(),
            ))
        })
        .collect()
}

/// Ends the agents that a server left behind when it crashed, with what they started. Otherwise two
/// agents could work in one session.
pub async fn end_left(names: Vec<String>) {
    let read = |name: &String| {
        let (process, started) = name.split_once(' ')?;
        Some((process.parse::<i32>().ok()?, started.parse::<u64>().ok()?))
    };
    let mut left: Vec<_> = names.iter().filter_map(read).collect();
    for signal in [Signal::TERM, Signal::KILL] {
        let mut told = false;
        for _ in 0..TRIES {
            let ids: Vec<_> = left.iter().map(|(process, _)| *process).collect();
            let now = started(&ids);
            // The system counts from its clock, which can have been put right since then.
            left.retain(|(process, then)| {
                now.get(process).is_some_and(|now| now.abs_diff(*then) <= 2)
            });
            if left.is_empty() {
                return;
            }
            if !std::mem::replace(&mut told, true) {
                for (process, _) in &left {
                    log(format_args!(
                        "process {process} of the last server still runs, so ADE ends it"
                    ));
                    // It leads its group. Nothing when it doesn't, because then it isn't ours.
                    if let Some(group) = rustix::process::Pid::from_raw(*process) {
                        let _ = kill_process_group(group, signal);
                    }
                }
            }
            tokio::time::sleep(PAUSE).await;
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
    /// Empty when the system lets nobody look into it.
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
    let mut ports: BTreeMap<(u16, Option<Pid>), bool> = BTreeMap::new();
    for (pid, address, port) in listening()? {
        *ports.entry((port, pid)).or_default() |= !is_loopback(address);
    }
    let own = std::process::id();
    let more = ports.len() > MAX_PORTS;
    let mut ports: Vec<_> = ports.into_iter().collect();
    // Those that others can reach must not get lost behind many that they can't.
    ports.sort_by_key(|((port, _), open)| (!open, *port));
    ports.truncate(MAX_PORTS);
    ports.sort_unstable();
    let ports = ports.into_iter().map(|((port, pid), open)| {
        let name = pid
            .and_then(|pid| system.process(pid))
            .map(|process| process.name());
        Port {
            port,
            open,
            program: visible_line(&name.unwrap_or_default().to_string_lossy()).into_owned(),
            session: pid.and_then(|pid| session_of.get(&pid)).cloned(),
            own: pid.is_some_and(|pid| pid.as_u32() == own),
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

/// Without a process when the system doesn't say which one it is.
type Listening = (Option<Pid>, IpAddr, u16);

#[cfg(target_os = "linux")]
fn listening() -> Result<Vec<Listening>> {
    use std::fs;
    use std::io::ErrorKind;

    let mut sockets = HashMap::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let text = match fs::read_to_string(file) {
            // Without IPv6, there is no second file.
            Err(error) if file.ends_with('6') && error.kind() == ErrorKind::NotFound => continue,
            text => text.context("the system doesn't say which ports are in use")?,
        };
        sockets.extend(text.lines().filter_map(read_socket));
    }
    let user = rustix::process::geteuid().as_raw();
    let mut unseen: HashSet<u64> = sockets
        .iter()
        .filter(|(_, socket)| socket.user == user)
        .map(|(inode, _)| *inode)
        .collect();
    let mut found = Vec::new();
    for process in fs::read_dir("/proc")?.flatten() {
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
                let inode = inode.parse::<u64>().ok()?;
                Some((inode, sockets.get(&inode)?))
            });
            if let Some((inode, socket)) = socket {
                unseen.remove(&inode);
                found.push((Some(Pid::from_u32(pid)), socket.address, socket.port));
            }
        }
    }
    // A program can forbid that others look into it.
    found.extend(unseen.iter().filter_map(|inode| {
        let socket = sockets.get(inode)?;
        Some((None, socket.address, socket.port))
    }));
    Ok(found)
}

#[derive(Debug, PartialEq)]
struct Socket {
    address: IpAddr,
    port: u16,
    /// The number of the user that made it.
    user: u32,
}

/// One line of `/proc/net/tcp`, when the socket listens.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn read_socket(line: &str) -> Option<(u64, Socket)> {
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
    let user = parts.get(7)?.parse().ok()?;
    let socket = Socket {
        address,
        port,
        user,
    };
    Some((parts.get(9)?.parse().ok()?, socket))
}

#[cfg(not(target_os = "linux"))]
fn listening() -> Result<Vec<Listening>> {
    let user = rustix::process::getuid().as_raw().to_string();
    let said = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-a", "-u", &user, "-Fpn"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .context("the system doesn't say which ports are in use")?;
    Ok(read_lsof(&String::from_utf8_lossy(&said.stdout)))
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
            found.extend(address.map(|address| (Some(pid), address, port)));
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
        let socket = |address, port| Socket {
            address,
            port,
            user: 1000,
        };
        let found = (4242, socket(Ipv4Addr::LOCALHOST.into(), 3000));
        assert_eq!(read_socket(&line(&here, "0A")), Some(found));
        assert_eq!(read_socket(&line(&here, "01")), None);
        let all = format!("{}:1F90", "0".repeat(32));
        let found = (4242, socket(Ipv6Addr::UNSPECIFIED.into(), 8080));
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
        assert_eq!(found[0], (Some(pid(71)), Ipv4Addr::LOCALHOST.into(), 3000));
        assert_eq!(found[1], (Some(pid(71)), Ipv6Addr::LOCALHOST.into(), 3000));
        assert_eq!(found[2], (Some(pid(82)), any, 5173));
        assert_eq!(found.len(), 4);
    }

    /// Such as one with file capabilities, or one that an agent told to hide.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_that_can_not_be_looked_into_should_still_have_its_port() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        const HIDES: &str = "import ctypes, socket, sys
assert ctypes.CDLL(None).prctl(4, 0, 0, 0, 0) == 0
s = socket.create_server(('127.0.0.1', 0))
print(s.getsockname()[1], flush=True)
sys.stdin.read()";
        let mut child = Command::new("python3")
            .args(["-c", HIDES])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port: u16 = line.trim().parse().unwrap();
        let found = read(&Running::default()).unwrap();
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(found.ports.iter().any(|one| one.port == port), "{port}");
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
