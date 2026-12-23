//! Things the user can do to the system, and how they are handed to an
//! elevated copy of the app when Windows asks for admin rights.

use crate::ProcId;
use crate::startup::Scope;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
  Start,
  Stop,
  Restart,
}

impl Verb {
  #[must_use]
  pub fn code(self) -> &'static str {
    match self {
      Verb::Start => "start",
      Verb::Stop => "stop",
      Verb::Restart => "restart",
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
  End(Vec<ProcId>),
  /// Ends Windows Explorer and has it start again: without it there is no
  /// desktop.
  RestartShell(ProcId),
  Service {
    name: String,
    verb: Verb,
  },
  Startup {
    scope: Scope,
    name: String,
    enable: bool,
  },
}

/// Why an action didn't happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
  pub message: String,
  /// The same action may work with admin rights.
  pub needs_admin: bool,
  /// What an elevated copy of us ends with, to say the same: Windows' number
  /// for the error, or that of a [`Reason`].
  pub code: u32,
}

impl Failure {
  /// One that can't be told by its number.
  pub fn plain(message: impl Into<String>) -> Self {
    Self {
      message: message.into(),
      needs_admin: false,
      code: 1,
    }
  }
}

/// Reasons that aren't Windows'.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
  Ourselves,
  Critical,
  NoAnswer,
}

impl Reason {
  const ALL: [Self; 3] = [Self::Ourselves, Self::Critical, Self::NoAnswer];
  /// Windows leaves numbers with this bit to programs.
  const FIRST: u32 = 1 << 29;

  #[must_use]
  pub fn text(self) -> &'static str {
    match self {
      Self::Ourselves => "This is Winoxide itself: quit it from its menu in the tray",
      Self::Critical => "Windows can't run without this process: ending it would crash the PC",
      Self::NoAnswer => "The service didn't answer in time",
    }
  }

  #[must_use]
  pub fn of(code: u32) -> Option<Self> {
    Self::ALL.into_iter().find(|r| r.code() == code)
  }

  #[must_use]
  pub fn code(self) -> u32 {
    Self::FIRST + self as u32
  }
}

impl From<Reason> for Failure {
  fn from(reason: Reason) -> Self {
    Self {
      message: reason.text().into(),
      needs_admin: false,
      code: reason.code(),
    }
  }
}

/// The argument that marks a run that performs one action and exits.
pub const FLAG: &str = "--perform";

impl Action {
  /// The arguments that make a new run perform this.
  #[must_use]
  pub fn to_args(&self) -> Vec<String> {
    let mut args = vec![FLAG.to_string()];
    match self {
      Action::End(ids) => {
        args.push("end".into());
        args.extend(ids.iter().map(|id| format!("{}:{}", id.pid, id.created)));
      }
      Action::RestartShell(id) => {
        args.extend(["restart-shell".into(), format!("{}:{}", id.pid, id.created)]);
      }
      Action::Service { name, verb } => {
        args.extend(["service".into(), verb.code().into(), name.clone()]);
      }
      Action::Startup {
        scope,
        name,
        enable,
      } => args.extend([
        "startup".into(),
        scope.code().into(),
        if *enable { "on" } else { "off" }.into(),
        name.clone(),
      ]),
    }
    args
  }

  /// The action in a run's arguments (the program's name left out), or
  /// `None` if they don't describe one.
  #[must_use]
  pub fn from_args(args: &[String]) -> Option<Self> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let process = |id: &&str| {
      let (pid, created) = id.split_once(':')?;
      Some(ProcId {
        pid: pid.parse().ok()?,
        created: created.parse().ok()?,
      })
    };
    match args.as_slice() {
      [flag, "end", ids @ ..] if *flag == FLAG && !ids.is_empty() => {
        let ids: Option<Vec<_>> = ids.iter().map(process).collect();
        ids.map(Action::End)
      }
      [flag, "restart-shell", id] if *flag == FLAG => process(id).map(Action::RestartShell),
      [flag, "service", verb, name] if *flag == FLAG => {
        let verb = [Verb::Start, Verb::Stop, Verb::Restart]
          .into_iter()
          .find(|v| v.code() == *verb)?;
        Some(Action::Service {
          name: (*name).to_string(),
          verb,
        })
      }
      [flag, "startup", scope, state, name] if *flag == FLAG => Some(Action::Startup {
        scope: Scope::from_code(scope)?,
        name: (*name).to_string(),
        enable: match *state {
          "on" => true,
          "off" => false,
          _ => return None,
        },
      }),
      _ => None,
    }
  }
}

/// `args` as one command line, quoted so that Windows splits it back the same.
#[must_use]
pub fn command_line(args: &[String]) -> String {
  args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}

fn quote(arg: &str) -> String {
  if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
    return arg.to_string();
  }
  let mut out = String::from('"');
  let mut slashes = 0;
  for c in arg.chars() {
    match c {
      '\\' => slashes += 1,
      '"' => {
        // Backslashes before a quote are doubled, and the quote escaped.
        out.extend(std::iter::repeat_n('\\', slashes + 1));
        slashes = 0;
      }
      _ => slashes = 0,
    }
    out.push(c);
  }
  out.extend(std::iter::repeat_n('\\', slashes));
  out.push('"');
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn actions_survive_their_arguments() {
    let all = [
      Action::End(vec![
        ProcId {
          pid: 4,
          created: 99,
        },
        ProcId { pid: 8, created: 1 },
      ]),
      Action::RestartShell(ProcId { pid: 8, created: 1 }),
      Action::Service {
        name: "Spooler".into(),
        verb: Verb::Restart,
      },
      Action::Startup {
        scope: Scope::MachineRun,
        name: "An app \"x\"".into(),
        enable: false,
      },
    ];
    for a in all {
      assert_eq!(Action::from_args(&a.to_args()), Some(a));
    }
  }

  #[test]
  fn a_reason_survives_as_a_number() {
    for reason in Reason::ALL {
      assert_eq!(Reason::of(reason.code()), Some(reason));
    }
    for code in [0, 1, 5, 101, 0xC000_0005] {
      assert_eq!(Reason::of(code), None);
    }
  }

  #[test]
  fn anything_else_is_refused() {
    let parse = |s: &str| {
      let args: Vec<String> = s.split(' ').map(str::to_string).collect();
      Action::from_args(&args)
    };
    assert_eq!(parse("end 4:1"), None);
    assert_eq!(parse("--perform end"), None);
    assert_eq!(parse("--perform end 4"), None);
    assert_eq!(parse("--perform service destroy x"), None);
  }

  #[test]
  fn quoting_follows_windows_rules() {
    let q = |s: &str| command_line(&[s.to_string()]);
    assert_eq!(q("plain"), "plain");
    assert_eq!(q("two words"), "\"two words\"");
    assert_eq!(q(""), "\"\"");
    assert_eq!(q(r#"a "b""#), r#""a \"b\"""#);
    assert_eq!(q(r"end slash\ "), r#""end slash\ ""#);
    assert_eq!(q(r"a b\"), r#""a b\\""#);
  }
}
