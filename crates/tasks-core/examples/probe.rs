//! Prints what the workers see for a few seconds (`probe [secs]`): a check of the sampling
//! without any UI. Changes nothing.

use std::collections::HashMap;
use std::time::Instant;

use tasks_core::{Update, format, sys, tree};

fn main() {
  let secs = std::env::args()
    .nth(1)
    .and_then(|s| s.parse().ok())
    .unwrap_or(5);
  let (tx, rx) = async_channel::bounded(64);
  let began = Instant::now();
  sys::start(tx);
  let (mut snapshots, mut counters, mut metas, mut icons) = (0, 0, 0, 0);
  let mut gpu = HashMap::new();
  let mut descriptions = HashMap::new();
  while began.elapsed().as_secs() < secs {
    let Ok(update) = rx.recv_blocking() else {
      break;
    };
    let at = began.elapsed().as_millis();
    match update {
      Update::Machine(m) => println!("{at} ms: {m:?}"),
      Update::Meta(path, m) => {
        metas += 1;
        icons += usize::from(m.icon.is_some());
        if let Some(d) = m.description {
          descriptions.insert(path, d);
        }
      }
      Update::Services(s) => println!("{at} ms: {} services", s.len()),
      Update::Startup(s) => {
        let on = s.iter().filter(|i| i.enabled).count();
        println!("{at} ms: {} startup entries, {on} on", s.len());
      }
      Update::Counters(c) => {
        counters += 1;
        if counters == 3 {
          println!(
            "{at} ms: disks {:?}\n nets {:?}\n gpus {:?}\n {} MHz, {} processes on a GPU",
            c.disks,
            c.nets,
            c.gpus,
            c.cpu_mhz,
            c.gpu_by_pid.len()
          );
        }
        gpu = c.gpu_by_pid;
      }
      Update::Snapshot(s) => {
        snapshots += 1;
        println!(
          "{at} ms: {} processes, {} paths, {} windows, CPU {:.1}%, {} cores, memory {}",
          s.procs.len(),
          s.paths.len(),
          s.windows.len(),
          s.cpu,
          s.cores.len(),
          format::bytes(s.memory.used())
        );
        if snapshots == 4 {
          let mut groups = tree::groups(
            &s,
            &tree::Known {
              descriptions: &descriptions,
              gpu_by_pid: &gpu,
              services: &HashMap::new(),
              windows_dir: r"C:\WINDOWS",
            },
          );
          let sort = tree::Sort {
            column: tree::Column::Cpu,
            descending: true,
          };
          tree::arrange(&mut groups, sort, None);
          for kind in tree::Kind::ALL {
            let of = groups.iter().filter(|g| g.kind == kind);
            println!("{}: {}", kind.title(), of.clone().count());
            for g in of.take(6) {
              println!(
                "  {} ({}) {} {} gpu {:.1}",
                g.name,
                g.members.len(),
                format::percent(g.usage.cpu),
                format::bytes(g.usage.memory),
                g.usage.gpu
              );
            }
          }
        }
      }
    }
  }
  println!("{metas} files read, {icons} icons, {counters} counter rounds");
}
