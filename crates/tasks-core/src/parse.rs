//! Reads the buffer `NtQuerySystemInformation(SystemProcessInformation)`
//! fills: one record per process, each followed by its threads.
//!
//! Every read is bounds-checked, so a layout that isn't what we expect ends
//! the list instead of crashing.

use crate::{ProcId, RawProc};

const THREAD_SIZE: usize = 80;
const THREADS_AT: usize = 256;
const WAITING: u32 = 5;
const SUSPENDED: u32 = 5;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
  Some(u16::from_le_bytes(
    b.get(at..at.checked_add(2)?)?.try_into().ok()?,
  ))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
  Some(u32::from_le_bytes(
    b.get(at..at.checked_add(4)?)?.try_into().ok()?,
  ))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
  Some(u64::from_le_bytes(
    b.get(at..at.checked_add(8)?)?.try_into().ok()?,
  ))
}

/// The processes in `buf`, which was filled while it lay at address `base`
/// (names are pointers into it). The idle process is left out.
#[must_use]
pub fn processes(buf: &[u8], base: u64) -> Vec<RawProc> {
  let mut out = Vec::with_capacity(512);
  let mut at = 0usize;
  while let Some((proc, next)) = record(buf, base, at) {
    if proc.id.pid != 0 {
      out.push(proc);
    }
    if next == 0 {
      break;
    }
    at += next;
  }
  out
}

fn record(buf: &[u8], base: u64, at: usize) -> Option<(RawProc, usize)> {
  let b = buf.get(at..)?;
  let next = u32_at(b, 0)? as usize;
  let threads = u32_at(b, 4)?;
  let id = ProcId {
    pid: u64_at(b, 80)? as u32,
    created: u64_at(b, 32)? as i64,
  };
  let name = name(buf, base, u16_at(b, 56)?, u64_at(b, 64)?)
    .unwrap_or_else(|| if id.pid == 0 { "Idle" } else { "System" }.to_string());
  let proc = RawProc {
    id,
    parent: u64_at(b, 88)? as u32,
    name,
    session: u32_at(b, 100)?,
    cpu_time: (u64_at(b, 40)? as i64).saturating_add(u64_at(b, 48)? as i64),
    memory: u64_at(b, 8)?,
    io_bytes: u64_at(b, 232)?.saturating_add(u64_at(b, 240)?),
    threads,
    handles: u32_at(b, 96)?,
    suspended: suspended(b, threads),
  };
  Some((proc, next))
}

fn name(buf: &[u8], base: u64, bytes: u16, address: u64) -> Option<String> {
  if bytes == 0 {
    return None;
  }
  let at = usize::try_from(address.checked_sub(base)?).ok()?;
  let raw = buf.get(at..at.checked_add(usize::from(bytes))?)?;
  let units: Vec<u16> = raw
    .as_chunks::<2>()
    .0
    .iter()
    .map(|c| u16::from_le_bytes(*c))
    .collect();
  Some(String::from_utf16_lossy(&units))
}

fn suspended(b: &[u8], threads: u32) -> bool {
  threads > 0
    && (0..threads as usize).all(|i| {
      let at = THREADS_AT + i * THREAD_SIZE;
      u32_at(b, at + 68) == Some(WAITING) && u32_at(b, at + 72) == Some(SUSPENDED)
    })
}

#[cfg(test)]
mod tests {
  use super::*;

  const BASE: u64 = 0x1_0000;

  fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
  }

  /// A record with one thread and its name after it.
  fn fake(pid: u64, name: &str, at: usize, last: bool, wait: u32) -> Vec<u8> {
    let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let name_at = THREADS_AT + THREAD_SIZE;
    let len = (name_at + units.len()).next_multiple_of(8);
    let mut b = vec![0u8; len];
    put(
      &mut b,
      0,
      &(if last { 0 } else { len as u32 }).to_le_bytes(),
    );
    put(&mut b, 4, &1u32.to_le_bytes());
    put(&mut b, 8, &4096u64.to_le_bytes());
    put(&mut b, 32, &77u64.to_le_bytes());
    put(&mut b, 40, &10u64.to_le_bytes());
    put(&mut b, 48, &5u64.to_le_bytes());
    put(&mut b, 56, &(units.len() as u16).to_le_bytes());
    put(&mut b, 64, &(BASE + (at + name_at) as u64).to_le_bytes());
    put(&mut b, 80, &pid.to_le_bytes());
    put(&mut b, 88, &4u64.to_le_bytes());
    put(&mut b, 96, &9u32.to_le_bytes());
    put(&mut b, 232, &100u64.to_le_bytes());
    put(&mut b, 240, &11u64.to_le_bytes());
    put(&mut b, THREADS_AT + 68, &WAITING.to_le_bytes());
    put(&mut b, THREADS_AT + 72, &wait.to_le_bytes());
    put(&mut b, name_at, &units);
    b
  }

  #[test]
  fn reads_records_names_and_counters() {
    let mut buf = fake(8, "a.exe", 0, false, 6);
    let second = fake(12, "бета.exe", buf.len(), true, SUSPENDED);
    buf.extend(second);
    let procs = processes(&buf, BASE);
    assert_eq!(procs.len(), 2);
    assert_eq!(procs[0].name, "a.exe");
    assert_eq!(
      procs[0].id,
      ProcId {
        pid: 8,
        created: 77
      }
    );
    assert_eq!(procs[0].cpu_time, 15);
    assert_eq!(procs[0].io_bytes, 111);
    assert_eq!(procs[0].memory, 4096);
    assert!(!procs[0].suspended);
    assert_eq!(procs[1].name, "бета.exe");
    assert!(procs[1].suspended);
  }

  #[test]
  fn a_cut_or_odd_buffer_ends_the_list() {
    let buf = fake(8, "a.exe", 0, false, 6);
    assert_eq!(processes(&buf, BASE).len(), 1, "next points past the end");
    assert_eq!(processes(&buf[..90], BASE), []);
    assert_eq!(processes(&[], BASE), []);
  }
}
