//! Programs that start with Windows, and the switch Windows keeps for each
//! (`Explorer\StartupApproved`): the same one its own Task Manager flips.

/// Where an entry is registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
  UserRun,
  MachineRun,
  MachineRun32,
  UserFolder,
  MachineFolder,
}

impl Scope {
  pub const ALL: [Scope; 5] = [
    Scope::UserRun,
    Scope::MachineRun,
    Scope::MachineRun32,
    Scope::UserFolder,
    Scope::MachineFolder,
  ];

  #[must_use]
  pub fn code(self) -> &'static str {
    match self {
      Scope::UserRun => "user-run",
      Scope::MachineRun => "machine-run",
      Scope::MachineRun32 => "machine-run32",
      Scope::UserFolder => "user-folder",
      Scope::MachineFolder => "machine-folder",
    }
  }

  #[must_use]
  pub fn from_code(code: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|s| s.code() == code)
  }

  /// For this user only, or everyone on the machine.
  #[must_use]
  pub fn whole_machine(self) -> bool {
    !matches!(self, Scope::UserRun | Scope::UserFolder)
  }

  /// The subkey of `StartupApproved` that holds its switches.
  #[must_use]
  pub fn approved(self) -> &'static str {
    match self {
      Scope::UserRun | Scope::MachineRun => "Run",
      Scope::MachineRun32 => "Run32",
      Scope::UserFolder | Scope::MachineFolder => "StartupFolder",
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupItem {
  pub scope: Scope,
  /// The value's or file's name: the entry's identity.
  pub name: String,
  pub command: String,
  /// The program in `command`, if it could be told.
  pub path: Option<String>,
  pub enabled: bool,
}

/// Whether a stored switch lets the entry start; no switch means yes.
#[must_use]
pub fn is_enabled(stored: Option<&[u8]>) -> bool {
  stored.and_then(<[u8]>::first).is_none_or(|b| b & 1 == 0)
}

/// The switch as Windows stores it: a state, then when it was turned off
/// (100 ns since 1601).
#[must_use]
pub fn switch(enabled: bool, now: u64) -> [u8; 12] {
  let mut out = [0u8; 12];
  if enabled {
    out[0] = 2;
  } else {
    out[0] = 3;
    out[4..].copy_from_slice(&now.to_le_bytes());
  }
  out
}

/// The program a command line starts.
#[must_use]
pub fn program(command: &str) -> Option<String> {
  let command = command.trim();
  if let Some(rest) = command.strip_prefix('"') {
    let path = rest.split('"').next()?;
    return (!path.is_empty()).then(|| path.to_string());
  }
  // Unquoted: up to the first `.exe` that ends a word.
  let lower = command.to_ascii_lowercase();
  let mut from = 0;
  while let Some(i) = lower.get(from..).and_then(|s| s.find(".exe")) {
    let end = from + i + 4;
    if lower
      .as_bytes()
      .get(end)
      .is_none_or(u8::is_ascii_whitespace)
    {
      return command.get(..end).map(str::to_string);
    }
    from = end;
  }
  command.split_whitespace().next().map(str::to_string)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn programs_are_found_in_commands() {
    let is = |c: &str, p: &str| assert_eq!(program(c).as_deref(), Some(p), "{c}");
    is(
      r#""C:\Program Files\A\a.exe" --min"#,
      r"C:\Program Files\A\a.exe",
    );
    is(r"C:\Program Files\A\a.exe -x", r"C:\Program Files\A\a.exe");
    is(r"C:\a.exe.d\b.EXE", r"C:\a.exe.d\b.EXE");
    is("rundll32 x.dll,Go", "rundll32");
    assert_eq!(program("  "), None);
    assert_eq!(program("\"\""), None);
  }

  #[test]
  fn switches_round_trip() {
    assert!(is_enabled(None));
    assert!(is_enabled(Some(&switch(true, 5))));
    assert!(!is_enabled(Some(&switch(false, 5))));
    assert!(is_enabled(Some(&[6, 0, 0, 0])));
    assert!(!is_enabled(Some(&[7, 0, 0, 0])));
  }

  #[test]
  fn scopes_have_codes() {
    for s in Scope::ALL {
      assert_eq!(Scope::from_code(s.code()), Some(s));
    }
  }
}
