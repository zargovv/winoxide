//! Disks, networks, GPUs and the processor's speed, from Windows'
//! performance counters.

use std::collections::{BTreeMap, HashMap};

use windows::Win32::Graphics::Dxgi::{
  CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Performance::{
  PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
  PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
  PdhOpenQueryW,
};
use windows::core::{HSTRING, PCWSTR};

use super::{text, text_at};
use crate::{Counters, DiskLoad, GpuLoad, NetLoad, gpu};

struct Adapter {
  key: String,
  name: String,
  memory: u64,
}

pub struct Counter {
  query: Option<PDH_HQUERY>,
  counters: HashMap<&'static str, PDH_HCOUNTER>,
  adapters: Vec<Adapter>,
}

/// `PDH_FMT_NOCAP100`, which the bindings lack: a boosted processor runs
/// above 100 % of its base speed.
const NO_CAP: u32 = 0x8000;

const DISK_IDLE: &str = r"\PhysicalDisk(*)\% Idle Time";
const DISK_READ: &str = r"\PhysicalDisk(*)\Disk Read Bytes/sec";
const DISK_WRITE: &str = r"\PhysicalDisk(*)\Disk Write Bytes/sec";
const NET_IN: &str = r"\Network Adapter(*)\Bytes Received/sec";
const NET_OUT: &str = r"\Network Adapter(*)\Bytes Sent/sec";
const GPU_BUSY: &str = r"\GPU Engine(*)\Utilization Percentage";
const GPU_MEMORY: &str = r"\GPU Adapter Memory(*)\Dedicated Usage";
const CPU_SPEED: &str = r"\Processor Information(_Total)\% Processor Performance";
const CPU_BASE: &str = r"\Processor Information(_Total)\Processor Frequency";

impl Drop for Counter {
  fn drop(&mut self) {
    if let Some(query) = self.query {
      // SAFETY: opened by us, closed once, and its counters with it.
      unsafe { PdhCloseQuery(query) };
    }
  }
}

impl Counter {
  pub fn new() -> Self {
    let mut query = PDH_HQUERY::default();
    // SAFETY: `query` receives the handle, closed with this.
    let opened = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &raw mut query) };
    let mut counters = HashMap::new();
    if opened == 0 {
      for path in [
        DISK_IDLE, DISK_READ, DISK_WRITE, NET_IN, NET_OUT, GPU_BUSY, GPU_MEMORY, CPU_SPEED,
        CPU_BASE,
      ] {
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: an open query, and a place for the counter.
        let added =
          unsafe { PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &raw mut counter) };
        if added == 0 {
          counters.insert(path, counter);
        } else {
          eprintln!("no counter {path}: {added:#x}");
        }
      }
      // Rates need a first reading to compare with.
      // SAFETY: an open query.
      unsafe { PdhCollectQueryData(query) };
    }
    Self {
      query: (opened == 0).then_some(query),
      counters,
      adapters: adapters(),
    }
  }

  fn read(&self, path: &str) -> Vec<(String, f64)> {
    let Some(counter) = self.counters.get(path) else {
      return Vec::new();
    };
    let format = PDH_FMT(PDH_FMT_DOUBLE.0 | NO_CAP);
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: without a buffer it only says how much room it needs.
    let asked = unsafe {
      PdhGetFormattedCounterArrayW(*counter, format, &raw mut size, &raw mut count, None)
    };
    if asked != PDH_MORE_DATA {
      return Vec::new();
    }
    // The names follow the items in the same buffer; whole items keep it aligned.
    let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (size as usize).div_ceil(item)];
    // SAFETY: the buffer has at least `size` bytes.
    let got = unsafe {
      PdhGetFormattedCounterArrayW(
        *counter,
        format,
        &raw mut size,
        &raw mut count,
        Some(items.as_mut_ptr()),
      )
    };
    if got != 0 {
      return Vec::new();
    }
    items
      .iter()
      .take(count as usize)
      // 0 and 1: valid data, and valid new data.
      .filter(|i| i.FmtValue.CStatus <= 1)
      // SAFETY: names are zero-terminated and in `items`; a double was asked for.
      .map(|i| unsafe { (text_at(i.szName.0), i.FmtValue.Anonymous.doubleValue) })
      .collect()
  }

  pub fn sample(&mut self) -> Counters {
    let Some(query) = self.query else {
      return Counters::default();
    };
    // SAFETY: an open query.
    unsafe { PdhCollectQueryData(query) };
    let (gpu_by_pid, by_adapter) = gpu::busiest(&self.read(GPU_BUSY));
    let memory = self.read(GPU_MEMORY);
    let gpus = self
      .adapters
      .iter()
      .map(|a| GpuLoad {
        name: a.name.clone(),
        busy: by_adapter.get(&a.key).copied().unwrap_or(0.0),
        memory_used: memory
          .iter()
          .filter(|(n, _)| gpu::adapter(n).is_some_and(|k| k.eq_ignore_ascii_case(&a.key)))
          .map(|(_, v)| *v as u64)
          .sum(),
        memory_total: a.memory,
      })
      .collect();
    let first = |path| self.read(path).first().map_or(0.0, |(_, v)| *v);
    Counters {
      disks: self.disks(),
      nets: self.nets(),
      gpus,
      gpu_by_pid,
      cpu_mhz: (first(CPU_BASE) * first(CPU_SPEED) / 100.0) as f32,
    }
  }

  fn disks(&self) -> Vec<DiskLoad> {
    let mut disks: BTreeMap<String, DiskLoad> = BTreeMap::new();
    for (path, set) in [
      (
        DISK_IDLE,
        (|d, v| d.active = (100.0 - v).clamp(0.0, 100.0)) as fn(&mut DiskLoad, f32),
      ),
      (DISK_READ, |d, v| d.read = v),
      (DISK_WRITE, |d, v| d.write = v),
    ] {
      for (name, value) in self.read(path) {
        if name != "_Total" {
          let disk = disks.entry(name.clone()).or_default();
          disk.name = name;
          set(disk, value as f32);
        }
      }
    }
    disks.into_values().collect()
  }

  fn nets(&self) -> Vec<NetLoad> {
    let mut nets: BTreeMap<String, NetLoad> = BTreeMap::new();
    for (path, set) in [
      (NET_IN, (|n, v| n.received = v) as fn(&mut NetLoad, f32)),
      (NET_OUT, |n, v| n.sent = v),
    ] {
      for (name, value) in self.read(path) {
        let net = nets.entry(name.clone()).or_default();
        net.name = name;
        set(net, value as f32);
      }
    }
    nets.into_values().collect()
  }
}

fn adapters() -> Vec<Adapter> {
  let mut out: Vec<Adapter> = Vec::new();
  // SAFETY: COM objects used while held, on this thread.
  unsafe {
    let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
      return out;
    };
    for i in 0.. {
      let Ok(adapter) = factory.EnumAdapters1(i) else {
        break;
      };
      let Ok(d) = adapter.GetDesc1() else { continue };
      if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
        continue;
      }
      let key = gpu::adapter_key(d.AdapterLuid.HighPart, d.AdapterLuid.LowPart);
      if out.iter().all(|a| a.key != key) {
        out.push(Adapter {
          key,
          name: text(&d.Description),
          memory: d.DedicatedVideoMemory as u64,
        });
      }
    }
  }
  out
}
