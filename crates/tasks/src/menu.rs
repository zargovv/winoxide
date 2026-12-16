//! The menu of a process, at the pointer it was asked for with.

use gpui::{AnyElement, Context, IntoElement as _, Window};
use look::{Menu, MenuItem};

use crate::app::Tasks;

impl Tasks {
  pub fn context_menu(&mut self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
    // While it folds away it is still about what was chosen.
    let about = self.menu.or(self.chosen);
    let armed = about.is_some_and(|c| self.is_armed(c));
    let end = MenuItem {
      danger: armed,
      ..MenuItem::new("end", if armed { "End anyway?" } else { "End task" })
    };
    let items = [
      end,
      MenuItem::new("folder", "Open file location"),
      MenuItem::new("copy", "Copy details"),
    ];
    let menu = Menu {
      open: self.menu.is_some(),
      at: self.menu_at,
      track: self.anchors.track("menu").into_any_element(),
    };
    let t = self.theme;
    look::menu(self, &t, menu, &items, window, cx, |this, i, _, cx| {
      let Some(c) = this.menu else { return };
      match i {
        0 => this.end(c, cx),
        1 => this.reveal(c, cx),
        _ => this.copy(c, cx),
      }
      // Asked to confirm: the menu stays for the answer.
      if i != 0 || !this.is_armed(c) {
        this.menu = None;
      }
    })
  }
}
