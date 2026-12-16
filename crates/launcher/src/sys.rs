//! What the launcher asks of the system. All of it may wait on other
//! programs or the disk: none of it runs on the window's thread.

#[cfg(target_os = "windows")]
mod win;

#[cfg(target_os = "windows")]
pub use win::{claim_single_run, launch, look, set_startup, startup};

#[cfg(not(target_os = "windows"))]
pub use other::{claim_single_run, launch, look, set_startup, startup};

/// Given when Windows starts us, which is no reason to say anything.
pub const AT_STARTUP: &str = "--startup";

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

#[cfg(not(target_os = "windows"))]
mod other {
  use crate::apps::{App, Found};

  pub fn claim_single_run(_again: impl Fn() + Send + 'static) -> bool {
    true
  }

  pub fn look() -> Vec<Found> {
    let ours = std::env::current_exe().unwrap_or_default();
    App::ALL
      .into_iter()
      .map(|app| Found {
        app,
        program: app.beside(&ours).filter(|p| p.is_file()),
        open: false,
        icon: None,
      })
      .collect()
  }

  pub fn launch(app: App, _new: bool) -> Result<(), String> {
    Err(format!("{} runs on Windows only", app.label()))
  }

  pub fn startup() -> bool {
    false
  }

  pub fn set_startup(_on: bool) -> Result<(), String> {
    Err("there is no Windows to start with".into())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_our_own_command_counts() {
    let ours = r"C:\W\winoxide-launcher.exe";
    assert!(starts(r#""C:\W\winoxide-launcher.exe" --startup"#, ours));
    assert!(starts(r"c:\w\WINOXIDE-launcher.exe", ours));
    // Left by a copy that was somewhere else.
    assert!(!starts(r#""D:\old\winoxide-launcher.exe""#, ours));
    assert!(!starts("", ours));
  }
}
