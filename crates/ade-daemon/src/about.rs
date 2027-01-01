//! What this computer is, and how busy it is. For the page of a server.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Serialize;
use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, MemoryRefreshKind, System};

use crate::store::now_ms;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    system: String,
    version: &'static str,
    up_since: i64,
    cpu: Cpu,
    memory: Memory,
    disk: Disk,
    /// How long this answer took here, so that the app can tell it from the way.
    took_ms: f64,
}

#[derive(Serialize)]
struct Cpu {
    /// From 0 to 1, over all cores.
    used: f32,
    cores: usize,
}

#[derive(Serialize)]
struct Memory {
    used: u64,
    total: u64,
}

#[derive(Serialize)]
struct Disk {
    free: u64,
    total: u64,
}

/// Counts the time of the processor between two questions.
pub struct Meter {
    /// Made at the first question, with the time of the last one.
    system: Mutex<Option<(System, Instant)>>,
    up_since: i64,
}

/// After such a pause, the last numbers say nothing about now.
const OLD: Duration = Duration::from_secs(30);

impl Default for Meter {
    fn default() -> Self {
        Self {
            system: Mutex::new(None),
            up_since: now_ms(),
        }
    }
}

impl Meter {
    /// Can take a moment the first time, so not on an async thread.
    pub fn read(&self, data: &Path) -> Result<About> {
        let began = Instant::now();
        let mut state = self.system.lock().unwrap_or_else(PoisonError::into_inner);
        let (system, last) = match &mut *state {
            Some(known) if known.1.elapsed() < OLD => known,
            other => {
                let mut system = System::new()?;
                system.refresh_cpu_usage();
                other.insert((system, Instant::now()))
            }
        };
        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL.saturating_sub(last.elapsed()));
        system.refresh_cpu_usage();
        *last = Instant::now();
        system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        let disk = rustix::fs::statvfs(data)?;
        Ok(About {
            system: name(),
            version: env!("CARGO_PKG_VERSION"),
            up_since: self.up_since,
            cpu: Cpu {
                used: (system.global_cpu_usage() / 100.0).clamp(0.0, 1.0),
                cores: system.cpus().len(),
            },
            memory: Memory {
                used: system.used_memory(),
                total: system.total_memory(),
            },
            disk: Disk {
                free: disk.f_bavail * disk.f_frsize,
                total: disk.f_blocks * disk.f_frsize,
            },
            took_ms: began.elapsed().as_secs_f64() * 1_000.0,
        })
    }
}

/// Such as "Ubuntu 24.04, x64".
pub fn name() -> String {
    let system = System::name().unwrap_or_else(|_| std::env::consts::OS.to_owned());
    let system = system.replace("Darwin", "macOS");
    let version = System::os_version().unwrap_or_default();
    let kind = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "ARM",
        other => other,
    };
    format!("{} , {kind}", format!("{system} {version}").trim()).replace(" ,", ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_should_say_what_it_has() {
        let meter = Meter::default();
        let about = meter.read(Path::new("/")).unwrap();
        assert!(about.system.contains(", "), "{}", about.system);
        assert!(about.cpu.cores > 0 && (0.0..=1.0).contains(&about.cpu.used));
        assert!(about.memory.used > 0 && about.memory.used <= about.memory.total);
        assert!(about.disk.free <= about.disk.total && about.disk.total > 0);
    }
}
