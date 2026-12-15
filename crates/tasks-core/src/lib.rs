//! Task Manager's model, without any UI.
//!
//! The logic (parsing, rates, grouping, startup entries) is plain Rust and
//! tested on any platform; [`sys`] talks to Windows.

pub mod action;
pub mod format;
pub mod gpu;
pub mod history;
pub mod parse;
pub mod rates;
pub mod startup;
pub mod sys;
pub mod tree;

use std::collections::HashMap;

/// A process, told apart from a later one that was given the same id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcId {
  pub pid: u32,
  /// When it started (100 ns since 1601).
  pub created: i64,
}

/// One process as the system reports it, counters since it started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawProc {
  pub id: ProcId,
  pub parent: u32,
  pub name: String,
  pub session: u32,
  /// Kernel + user time (100 ns).
  pub cpu_time: i64,
  /// Private working set, the figure Task Manager calls Memory.
  pub memory: u64,
  /// Bytes read and written by any means, network and pipes included.
  pub io_bytes: u64,
  pub threads: u32,
  pub handles: u32,
  /// Every thread is suspended (an idle store app, for example).
  pub suspended: bool,
}

/// A process over the last interval.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
  pub raw: RawProc,
  /// Share of the whole machine's processor time, 0 to 100.
  pub cpu: f32,
  /// Bytes per second.
  pub io: f32,
}

/// A top-level window's say about its process.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInfo {
  pub title: String,
  pub hung: bool,
}

/// Memory as a whole, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
  pub total: u64,
  pub available: u64,
  pub cached: u64,
  pub committed: u64,
  pub commit_limit: u64,
  pub paged_pool: u64,
  pub nonpaged_pool: u64,
}

impl Memory {
  #[must_use]
  pub fn used(&self) -> u64 {
    self.total.saturating_sub(self.available)
  }

  /// 0 to 100.
  #[must_use]
  pub fn percent(&self) -> f32 {
    if self.total == 0 {
      return 0.0;
    }
    (self.used() as f64 / self.total as f64 * 100.0) as f32
  }
}

/// Everything the one-second sampler sees.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
  pub procs: Vec<Proc>,
  pub windows: HashMap<u32, WindowInfo>,
  /// Executable paths by process; missing for the system's own.
  pub paths: HashMap<ProcId, String>,
  /// 0 to 100.
  pub cpu: f32,
  pub cores: Vec<f32>,
  pub memory: Memory,
  pub uptime_secs: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskLoad {
  /// As the system numbers it: `0 C: D:`.
  pub name: String,
  /// Share of the time it was busy, 0 to 100.
  pub active: f32,
  pub read: f32,
  pub write: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetLoad {
  pub name: String,
  pub received: f32,
  pub sent: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuLoad {
  pub name: String,
  /// Its busiest engine, 0 to 100.
  pub busy: f32,
  pub memory_used: u64,
  pub memory_total: u64,
}

/// What the performance counters say; slower to read than a [`Snapshot`].
#[derive(Clone, Debug, Default)]
pub struct Counters {
  pub disks: Vec<DiskLoad>,
  pub nets: Vec<NetLoad>,
  pub gpus: Vec<GpuLoad>,
  /// A process's busiest GPU engine, 0 to 100.
  pub gpu_by_pid: HashMap<u32, f32>,
  pub cpu_mhz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
  Running,
  Stopped,
  /// Starting, stopping or paused.
  Between,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
  pub name: String,
  pub title: String,
  pub state: ServiceState,
  pub pid: u32,
}

/// A 32-bit picture, BGRA, straight alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
  pub side: u32,
  pub bgra: Vec<u8>,
}

/// What an executable says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileMeta {
  pub description: Option<String>,
  pub icon: Option<Icon>,
}

/// Facts that don't change while the machine runs.
#[derive(Clone, Debug, Default)]
pub struct Machine {
  pub cpu_name: String,
  pub windows_dir: String,
  pub elevated: bool,
}

/// What the workers send.
pub enum Update {
  Machine(Machine),
  Snapshot(Box<Snapshot>),
  Counters(Box<Counters>),
  Services(Vec<Service>),
  Startup(Vec<startup::StartupItem>),
  Meta(String, FileMeta),
}
