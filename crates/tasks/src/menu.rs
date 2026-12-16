//! The menu of a process, at the pointer it was asked for with.

use gpui::{ClipboardItem, Context, Pixels, Point, Window};
use look::{Contents, MenuHost, MenuItem, Menus};

use crate::app::{Chosen, Fold, Tasks};

#[derive(Clone, Copy, Debug)]
pub enum Do {
  End,
  Fold(bool),
  Reveal,
  CopyAll,
  CopyName,
  CopyPid,
  CopyPath,
}

impl Tasks {
  /// Opens the menu of a line.
  pub fn ask(&mut self, c: Chosen, at: Point<Pixels>, cx: &mut Context<Self>) {
    self.choose(Some(c));
    self.about = Some(c);
    let has_path = self.path_of(c).is_some();
    let many = c.whole && self.group_of(c).is_some_and(|g| g.members.len() > 1);
    let mut rows = vec![MenuItem::new("end", "End task", Do::End).hint("Del")];
    if many {
      let open = self.open.contains(&c.id);
      let (label, hint) = if open {
        ("Hide its processes", "←")
      } else {
        ("Show its processes", "→")
      };
      rows.push(MenuItem::new("processes", label, Do::Fold(!open)).hint(hint));
    }
    rows.push(
      MenuItem::new("folder", "Open file location", Do::Reveal)
        .enabled(has_path)
        .apart(),
    );
    let copies = vec![
      MenuItem::new("copy", "Everything", Do::CopyAll),
      MenuItem::new("program", "Name", Do::CopyName).apart(),
      MenuItem::new("processes", "PID", Do::CopyPid),
      MenuItem::new("folder", "Path", Do::CopyPath).enabled(has_path),
    ];
    let copy = MenuItem::leading("Copy", copies);
    rows.push(MenuItem {
      mark: look::Mark::Glyph("copy"),
      ..copy
    });
    let contents = Contents {
      strip: Vec::new(),
      rows,
    };
    self.menus.open(at, contents, 0);
    cx.notify();
  }
}

impl MenuHost for Tasks {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(c) = self.about else { return false };
    let copied = match act {
      Do::End => {
        self.end(c, cx);
        // Asked to confirm: the menu stays for the answer.
        let armed = self.is_armed(c);
        if armed && let Some(end) = self.menus.contents().and_then(|m| m.rows.first_mut()) {
          end.label = "End anyway?".into();
          end.danger = true;
        }
        return armed;
      }
      Do::Fold(open) => {
        self.set_fold(Fold::Group(c.id), open, cx);
        None
      }
      Do::Reveal => {
        self.reveal(c, cx);
        None
      }
      Do::CopyAll => {
        self.copy(c, cx);
        None
      }
      Do::CopyName => self.describe(c).map(|(name, _)| (name, "Name copied")),
      Do::CopyPid => Some((c.id.pid.to_string(), "PID copied")),
      Do::CopyPath => self.path_of(c).map(|p| (p, "Path copied")),
    };
    if let Some((text, said)) = copied {
      cx.write_to_clipboard(ClipboardItem::new_string(text));
      self.say(said, cx);
    }
    false
  }
}
