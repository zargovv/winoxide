//! A made-up machine, so the app opens and can be worked on without Windows.

use std::collections::HashMap;
use std::time::Duration;

use async_channel::Sender;

use crate::action::{Action, Failure};
use crate::held::Found;
use crate::startup::{Scope, StartupItem};
use crate::{
  Machine, Memory, Proc, ProcId, RawProc, Service, ServiceState, Snapshot, Update, WindowInfo,
};

fn snapshot(tick: u32) -> Snapshot {
  let gb = 1_073_741_824;
  let procs = (1..120u32)
    .map(|pid| Proc {
      raw: RawProc {
        id: ProcId {
          pid,
          created: i64::from(pid),
        },
        parent: if pid % 5 == 0 { pid } else { pid - pid % 5 },
        name: format!("program-{}.exe", pid / 5),
        memory: u64::from(pid % 37) * 9_000_000,
        ..RawProc::default()
      },
      cpu: ((pid * 7 + tick) % 23) as f32 / 9.0,
      io: ((pid + tick) % 11) as f32 * 40_000.0,
    })
    .collect();
  Snapshot {
    procs,
    windows: HashMap::from([(
      10,
      WindowInfo {
        title: "A document".into(),
        hung: false,
      },
    )]),
    cpu: 20.0 + (tick % 30) as f32,
    cores: (0..16).map(|c| ((c * 13 + tick) % 100) as f32).collect(),
    memory: Memory {
      total: 32 * gb,
      available: 14 * gb,
      cached: 9 * gb,
      committed: 24 * gb,
      commit_limit: 40 * gb,
      ..Memory::default()
    },
    uptime_secs: u64::from(tick),
    ..Snapshot::default()
  }
}

/// Starts the workers.
pub fn start(updates: Sender<Update>) {
  std::thread::spawn(move || {
    let first = [
      Update::Machine(Machine {
        cpu_name: "Pretend processor".into(),
        ..Machine::default()
      }),
      Update::Services(vec![Service {
        name: "pretend".into(),
        title: "Pretend service".into(),
        state: ServiceState::Running,
        pid: 3,
      }]),
      Update::Startup(vec![StartupItem {
        scope: Scope::UserRun,
        name: "Pretend".into(),
        command: "pretend.exe".into(),
        path: None,
        enabled: true,
      }]),
    ];
    for u in first {
      if updates.send_blocking(u).is_err() {
        return;
      }
    }
    for tick in 0.. {
      let sent = updates
        .send_blocking(Update::Snapshot(Box::new(snapshot(tick))))
        .and_then(|()| updates.send_blocking(Update::Counters(Box::default())));
      if sent.is_err() {
        return;
      }
      std::thread::sleep(Duration::from_secs(1));
    }
  });
}

/// Nothing to raise here.
pub fn urgent(_on: bool) {}

fn unsupported() -> Failure {
  Failure::plain("This only works on Windows")
}

/// # Errors
/// Always: there is nothing real to act on.
pub fn perform(_action: &Action) -> Result<(), Failure> {
  Err(unsupported())
}

/// # Errors
/// Always: there is nothing real to act on.
pub fn perform_elevated(_action: &Action) -> Result<(), Failure> {
  Err(unsupported())
}

/// # Errors
/// Always: there is nothing real to open.
pub fn open(_place: &super::Place) -> Result<(), Failure> {
  Err(unsupported())
}

/// # Errors
/// Always: there is nothing real to run.
pub fn run(_line: &str, _as_admin: bool) -> Result<(), Failure> {
  Err(unsupported())
}

/// # Errors
/// If there is nothing there. Two made-up programs have everything open.
pub fn who_has(path: &std::path::Path) -> Result<Found, Failure> {
  super::there(&path.to_string_lossy())?;
  let by = [10, 12].map(|pid| ProcId {
    pid,
    created: i64::from(pid),
  });
  Ok(Found {
    by: by.into(),
    more: false,
  })
}
