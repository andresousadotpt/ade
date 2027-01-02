//! The computers of the user's Tailscale network. It only reads.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

const PATIENCE: Duration = Duration::from_secs(5);
/// Where the app for the Mac has it, when it is not in `PATH`.
const ON_A_MAC: &str = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Missing,
    SignedOut,
    Stopped,
    Ready,
    /// It said something that ADE can't read.
    #[default]
    Unknown,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Tailnet {
    pub state: State,
    /// Those that can run ADE's server, without this one.
    pub machines: Vec<Machine>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Machine {
    pub name: String,
    /// Its full name in the network.
    pub address: String,
    pub system: String,
    pub online: bool,
    /// It lets people in with Tailscale SSH, so without keys.
    pub ssh: bool,
    /// Whether the way there is direct, or goes through a relay. Nothing when nothing went there lately.
    pub direct: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    backend_state: String,
    #[serde(default)]
    peer: Option<BTreeMap<String, Peer>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct Peer {
    #[serde(rename = "DNSName")]
    dns_name: String,
    #[serde(rename = "OS")]
    os: String,
    online: bool,
    active: bool,
    #[serde(rename = "CurAddr")]
    direct_address: String,
    relay: String,
    peer_relay: String,
    #[serde(rename = "sshHostKeys")]
    ssh_keys: Option<Vec<String>>,
}

pub async fn look() -> Tailnet {
    let program = if cfg!(target_os = "macos") && Path::new(ON_A_MAC).exists() {
        ON_A_MAC
    } else {
        "tailscale"
    };
    let asked = Command::new(program)
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(PATIENCE, asked).await {
        Ok(Ok(said)) => read(&said.stdout),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => Tailnet {
            state: State::Missing,
            ..Tailnet::default()
        },
        _ => Tailnet::default(),
    }
}

fn read(json: &[u8]) -> Tailnet {
    let state = |state| Tailnet {
        state,
        ..Tailnet::default()
    };
    // Without its service, it prints only an error.
    if json.trim_ascii().is_empty() {
        return state(State::Stopped);
    }
    let Ok(status) = serde_json::from_slice::<Status>(json) else {
        return state(State::Unknown);
    };
    match status.backend_state.as_str() {
        "Running" => {}
        "NeedsLogin" | "NeedsMachineAuth" => return state(State::SignedOut),
        "Stopped" | "NoState" | "Starting" => return state(State::Stopped),
        _ => return state(State::Unknown),
    }
    let peers = status.peer.unwrap_or_default().into_values();
    let mut machines: Vec<_> = peers.filter_map(machine).collect();
    machines.sort_by(|a, b| (!a.online, &a.name).cmp(&(!b.online, &b.name)));
    Tailnet {
        state: State::Ready,
        machines,
    }
}

fn machine(peer: Peer) -> Option<Machine> {
    let address = peer.dns_name.trim_end_matches('.');
    let fits = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let is_name = !address.starts_with('-') && address.bytes().all(fits);
    let name = address.split('.').next().filter(|name| !name.is_empty())?;
    let system = match peer.os.as_str() {
        "linux" => "Linux",
        "macOS" => "macOS",
        _ => return None,
    };
    is_name.then(|| Machine {
        name: name.to_owned(),
        address: address.to_owned(),
        system: system.to_owned(),
        online: peer.online,
        ssh: peer.ssh_keys.is_some_and(|keys| !keys.is_empty()),
        direct: if !peer.direct_address.is_empty() {
            Some(true)
        } else if peer.active && !(peer.relay.is_empty() && peer.peer_relay.is_empty()) {
            Some(false)
        } else {
            None
        },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn said(json: &serde_json::Value) -> Tailnet {
        read(json.to_string().as_bytes())
    }

    #[test]
    fn each_state_should_have_its_own_answer() {
        let of = |state: &str| said(&json!({ "BackendState": state, "Peer": null })).state;
        assert_eq!(of("NeedsLogin"), State::SignedOut);
        assert_eq!(of("Stopped"), State::Stopped);
        assert_eq!(of("Running"), State::Ready);
        assert_eq!(of("SomethingNew"), State::Unknown);
        assert_eq!(read(b"").state, State::Stopped);
        assert_eq!(read(b"not json").state, State::Unknown);
    }

    #[test]
    fn only_computers_that_can_run_a_server_should_be_listed() {
        let peer = |name: &str, os: &str, online: bool| json!({ "HostName": "x", "DNSName": name, "OS": os, "Online": online });
        let found = said(&json!({
            "BackendState": "Running",
            "Self": peer("this-mac.example.ts.net.", "macOS", true),
            "Peer": {
                "a": peer("old-laptop.example.ts.net.", "linux", false),
                "b": peer("mac-mini.example.ts.net.", "macOS", true),
                "c": peer("phone.example.ts.net.", "android", true),
                "d": peer("hetzner-1.example.ts.net.", "linux", true),
                "e": peer("-oProxyCommand=ls", "linux", true),
                "f": peer("", "linux", true),
            },
        }));
        let names: Vec<_> = found.machines.iter().map(|one| &one.name).collect();
        assert_eq!(names, ["hetzner-1", "mac-mini", "old-laptop"]);
        assert_eq!(found.machines[0].address, "hetzner-1.example.ts.net");
        assert!(!found.machines[2].online);
        assert_eq!(
            (found.machines[0].ssh, found.machines[0].direct),
            (false, None)
        );
    }

    #[test]
    fn the_way_to_a_computer_should_be_known() {
        let way = |more: serde_json::Value| {
            let mut peer =
                json!({ "DNSName": "hetzner-1.example.ts.net.", "OS": "linux", "Online": true });
            let more = more.as_object().unwrap().clone();
            peer.as_object_mut().unwrap().extend(more);
            let found = said(&json!({ "BackendState": "Running", "Peer": { "a": peer } }));
            (found.machines[0].ssh, found.machines[0].direct)
        };
        assert_eq!(
            way(json!({ "CurAddr": "203.0.113.24:41641", "Relay": "fra", "Active": true })),
            (false, Some(true))
        );
        assert_eq!(
            way(json!({ "CurAddr": "", "Relay": "fra", "Active": true })),
            (false, Some(false))
        );
        // Before the first packet, nobody knows it.
        assert_eq!(
            way(json!({ "CurAddr": "", "Relay": "fra", "Active": false })),
            (false, None)
        );
        assert_eq!(
            way(json!({ "sshHostKeys": ["ssh-ed25519 AAAA"] })),
            (true, None)
        );
        assert_eq!(way(json!({ "sshHostKeys": null })), (false, None));
    }
}
