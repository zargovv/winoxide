//! What Winoxide asks of the system. All of it may wait on other programs or
//! the disk: none of it runs on a window's thread.

#[cfg(target_os = "windows")]
mod win;

#[cfg(target_os = "windows")]
pub use win::{
  Summon, carry_startup_over, claim_single_run, ending, now, set_startup, start_ourselves, startup,
  wait_for,
};

#[cfg(not(target_os = "windows"))]
pub use other::{
  Summon, carry_startup_over, claim_single_run, ending, now, set_startup, start_ourselves, startup,
  wait_for,
};

/// Whether a command in the registry's `Run` key starts this program.
#[cfg_attr(
  not(any(target_os = "windows", test)),
  expect(dead_code, reason = "used on Windows only")
)]
fn starts(command: &str, ours: &str) -> bool {
  let command = command.trim_start().trim_start_matches('"');
  command
    .get(..ours.len())
    .is_some_and(|c| c.eq_ignore_ascii_case(ours))
}

/// The launcher Winoxide used to be, if it was in the folder `ours` is in,
/// under either of its names.
#[cfg_attr(
  not(any(target_os = "windows", test)),
  expect(dead_code, reason = "used on Windows only")
)]
fn starts_the_old_launcher(command: &str, ours: &str) -> bool {
  let Some((folder, _)) = ours.rsplit_once('\\') else {
    return false;
  };
  let old = ["launcher.exe", "winoxide-launcher.exe"];
  old
    .iter()
    .any(|name| starts(command, &format!(r"{folder}\{name}")))
}

#[cfg(not(target_os = "windows"))]
mod other {
  use std::ffi::OsString;
  use std::sync::Arc;

  use lithe::Shortcut;
  use plugin::Home;

  /// No clock is asked.
  pub fn now() -> String {
    "some time".into()
  }

  /// Nobody could ask this run for anything.
  pub fn ending() {}

  /// Nobody is heard.
  pub struct Summon;

  impl Summon {
    #[expect(clippy::unnecessary_wraps, reason = "the same as on Windows")]
    pub fn start(_: &'static str, _: &Shortcut, _: Arc<dyn Home>) -> std::io::Result<Self> {
      Ok(Self)
    }
  }

  pub fn claim_single_run(
    _wish: Option<&[OsString]>,
    _again: impl Fn(Vec<OsString>) + Send + 'static,
  ) -> bool {
    true
  }

  pub fn start_ourselves(_args: &[&str]) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
  }

  pub fn wait_for(_process: u32) -> Option<u32> {
    None
  }

  pub fn startup() -> bool {
    false
  }

  pub fn set_startup(_on: bool) -> Result<(), String> {
    Err("there is no Windows to start with".into())
  }

  pub fn carry_startup_over() {}
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_our_own_command_counts() {
    let ours = r"C:\W\winoxide.exe";
    assert!(starts(r#""C:\W\winoxide.exe" --startup"#, ours));
    assert!(starts(r"c:\w\WINOXIDE.exe", ours));
    // Left by a copy that was somewhere else.
    assert!(!starts(r#""D:\old\winoxide.exe""#, ours));
    assert!(!starts("", ours));
  }

  #[test]
  fn only_the_launcher_we_replaced_is_carried_over() {
    let ours = r"C:\W\winoxide.exe";
    let old = |command| starts_the_old_launcher(command, ours);
    assert!(old(r#""C:\W\launcher.exe" --startup"#));
    assert!(old(r#""C:\W\winoxide-launcher.exe" --startup"#));
    assert!(!old(r#""D:\W\launcher.exe" --startup"#), "another copy's");
    assert!(!old(r#""C:\W\winoxide.exe" --startup"#), "ours already");
  }
}
