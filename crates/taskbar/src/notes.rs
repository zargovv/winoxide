//! The notifications, app by app: the latest of each, and the rest on demand.
//! They are Windows' own: what is taken away here is gone there too.

use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, img, px,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, layer, mix, press_scale, scroll_area};
use look::Theme;

use crate::bar::View;
use crate::draw::{NAME, SMALL, on};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::state::ICON;
use crate::sys::{self, Date, Note};

const HEAD: f32 = 40.0;
/// As tall as makes the panel the calendar's height: it doesn't change with
/// what comes.
const LIST: f32 = 292.0;
const FACE: f32 = 18.0;

/// One app's, the latest first.
#[derive(Debug, PartialEq)]
struct Group<'a> {
  app: &'a str,
  all: Vec<&'a Note>,
}

/// In the order of their latest.
fn groups(all: &[Note]) -> Vec<Group<'_>> {
  let mut groups: Vec<Group> = Vec::new();
  for note in all {
    let own = if note.app.is_empty() {
      &note.name
    } else {
      &note.app
    };
    match groups.iter_mut().find(|g| g.app == own) {
      Some(group) => group.all.push(note),
      None => groups.push(Group {
        app: own,
        all: vec![note],
      }),
    }
  }
  groups
}

/// "Now", "12 min", then the time, and from yesterday on the day.
fn since(note: &Note, now: i64, today: Date) -> String {
  match (now - note.at) / 60 {
    ..1 => "Now".into(),
    m @ 1..60 => format!("{m} min ago"),
    _ if note.date == today => note.time.clone(),
    _ => note.short.clone(),
  }
}

impl View {
  pub(crate) fn note_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let s = self.state.read(cx);
    let (notes, today, seen) = (s.notes.clone(), s.now.today, s.noted);
    let some = !notes.all.is_empty();
    let clear = some.then(|| self.clear_all(t, cx));
    let head = div()
      .h(px(HEAD))
      .pl(px(10.))
      .flex()
      .items_center()
      .text_size(px(NAME + 2.0))
      .child(div().flex_1().child("Notifications"))
      .children(clear);
    let list = if some {
      let now = SystemTime::now().duration_since(UNIX_EPOCH);
      let now = now.map_or(0, |n| n.as_secs() as i64);
      let mut cards = Vec::new();
      for group in groups(&notes.all) {
        cards.push(self.group(&group, (now, today, seen), t, cx));
      }
      let cards = div()
        .w(px(INNER))
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(cards);
      let (handle, rails, style) = (self.noted.clone(), self.rails.clone(), t.bars());
      scroll_area(self, "notes", &handle, &rails, &style, cx, cards)
    } else {
      let words = match notes.allowed {
        Some(true) => "Nothing new",
        Some(false) => "Windows doesn't let apps read them",
        None => "",
      };
      div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .text_color(t.dim)
        .children((!words.is_empty()).then(|| icon("bell", 28.0, t.faint)))
        .child(words)
        .into_any_element()
    };
    let list = div().w(px(INNER)).h(px(LIST)).child(list);
    let end = if notes.allowed == Some(false) {
      self.line("notes", "Let apps read them".into(), t, cx, || {
        sys::open_page("ms-settings:privacy-notifications");
      })
    } else {
      self.line("notes", "Notification settings".into(), t, cx, || {
        sys::open_page("ms-settings:notifications");
      })
    };
    vec![
      row("notes", HEAD, head.into_any_element()),
      row("list", LIST, list.into_any_element()),
      ruled("notes.end", LINE, end, t),
    ]
  }

  fn clear_all(&mut self, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let (hover, press) = hp(self, "notes:clear");
    let words = layer(div().child("Clear all")).scale(press_scale(press, 0.06));
    let button = div()
      .id("notes:clear")
      .h(px(26.))
      .px(px(10.))
      .rounded(px(7.))
      .flex()
      .items_center()
      .text_size(px(NAME))
      .text_color(mix(t.dim, t.text, hover))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(words)
      .on_click(cx.listener(|v, _, _, cx| {
        v.state.update(cx, |s, cx| {
          let all = s.notes.all.iter().map(|n| n.id).collect();
          s.take_away(all, cx);
        });
      }));
    interactive("notes:clear", button, cx).into_any_element()
  }

  /// One app's: what it is called, its latest, and how many more there are.
  fn group(
    &mut self,
    group: &Group,
    (now, today, seen): (i64, Date, i64),
    t: &Theme,
    cx: &Context<Self>,
  ) -> AnyElement {
    let Some(first) = group.all.first() else {
      return div().into_any_element();
    };
    let key = format!("notes:{}", group.app);
    let known = self.state.read(cx).known.get(&first.app);
    let picture = known.and_then(|k| k.icon.at(ICON, self.monitor.scale));
    let picture = picture.map_or_else(
      || icon("bell", FACE, t.dim).into_any_element(),
      |p| img(p).size(px(FACE)).into_any_element(),
    );
    let name = match (&*first.name, known.map(|k| k.name.to_string())) {
      ("", Some(name)) if !name.is_empty() => name,
      ("", _) => "Another program".into(),
      (name, _) => name.into(),
    };
    let ids: Vec<u32> = group.all.iter().map(|n| n.id).collect();
    let head = div()
      .h(px(26.))
      .pl(px(10.))
      .pr(px(4.))
      .flex()
      .items_center()
      .gap(px(8.))
      .text_size(px(SMALL))
      .text_color(t.dim)
      .child(picture)
      .child(div().flex_1().min_w_0().truncate().child(name))
      .child(self.dismiss(&key, ids, t, cx));
    let opened = self.opened.contains(group.app);
    let shown = if opened { group.all.len() } else { 1 };
    let mut each = Vec::new();
    for note in group.all.iter().take(shown) {
      let when = since(note, now, today);
      each.push(self.note(note, &key, when, note.at > seen, t, cx));
    }
    let more = (group.all.len() > 1).then(|| {
      let words = if opened {
        "Show less".to_string()
      } else {
        format!("{} more", group.all.len() - 1)
      };
      let key = format!("{key}:more");
      let (hover, press) = hp(self, &key);
      let app = group.app.to_string();
      let button = div()
        .id(SharedString::from(key.clone()))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .text_size(px(SMALL))
        .text_color(mix(t.dim, t.text, hover))
        .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
        .child(layer(div().child(words)).scale(press_scale(press, 0.04)))
        .on_click(cx.listener(move |v, _, _, cx| {
          if !v.opened.remove(&app) {
            v.opened.insert(app.clone());
          }
          cx.notify();
        }));
      interactive(&key, button, cx)
    });
    div()
      .flex_none()
      .w(px(INNER))
      .pt(px(4.))
      .rounded(px(9.))
      .bg(t.field)
      .child(head)
      .children(each)
      .children(more)
      .into_any_element()
  }

  /// A click opens its app: Windows tells nobody else what else it would do.
  fn note(
    &mut self,
    note: &Note,
    group: &str,
    when: String,
    new: bool,
    t: &Theme,
    cx: &Context<Self>,
  ) -> AnyElement {
    let key = format!("{group}:{}", note.id);
    let (hover, press) = hp(self, &key);
    let dot = || {
      let dot = div().flex_none().size(px(6.)).rounded_full();
      dot.bg(t.accent)
    };
    let title = div()
      .flex()
      .items_center()
      .gap(px(6.))
      .text_size(px(NAME))
      .children(new.then(dot))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .child(if note.title.is_empty() {
            "New notification".to_string()
          } else {
            note.title.replace('\n', " ")
          }),
      )
      .child(
        div()
          .flex_none()
          .text_size(px(SMALL))
          .text_color(t.dim)
          .child(when),
      );
    let mut content = div()
      .py(px(6.))
      .px(px(10.))
      .line_height(px(17.))
      .child(title);
    if !note.body.is_empty() {
      let body = div().text_size(px(SMALL)).text_color(t.dim).line_clamp(3);
      content = content.child(body.child(note.body.clone()));
    }
    let (id, app) = (note.id, note.app.clone());
    let el = div()
      .id(SharedString::from(key.clone()))
      .rounded(px(9.))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(content).scale(press_scale(press, 0.02)))
      .on_click(cx.listener(move |v, _, _, cx| {
        v.set_panel(None, cx);
        v.state.update(cx, |s, cx| {
          s.take_away(vec![id], cx);
          s.bring(&app, cx);
        });
      }));
    interactive(&key, el, cx).into_any_element()
  }

  /// Takes these away.
  fn dismiss(&mut self, group: &str, ids: Vec<u32>, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let key = format!("{group}:dismiss");
    let (hover, press) = hp(self, &key);
    let cross = icon("close", 12.0, mix(t.faint, t.text, hover));
    let button = div()
      .id(SharedString::from(key.clone()))
      .flex_none()
      .size(px(24.))
      .rounded(px(7.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(cross).scale(press_scale(press, 0.12)))
      .on_click(cx.listener(move |v, _, _, cx| {
        let ids = ids.clone();
        v.state.update(cx, |s, cx| s.take_away(ids, cx));
      }));
    interactive(&key, button, cx).into_any_element()
  }

  /// On the clock, while there is something new.
  pub(crate) fn news(&mut self, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let s = self.state.read(cx);
    let there = on(s.news() > 0 && self.panel != Some("clock"));
    let there = self.m.spring(Key::new("news"), there, SpringCfg::PLAYFUL);
    let dot = div().size(px(7.)).rounded_full().bg(t.accent);
    let dot = layer(dot)
      .scale(there.max(0.0))
      .opacity(there.clamp(0.0, 1.0));
    div()
      .absolute()
      .left(px(-12.))
      .top(px(4.))
      .child(dot)
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn note(id: u32, app: &str, at: i64) -> Note {
    Note {
      id,
      app: app.into(),
      at,
      time: "9:41 AM".into(),
      short: "12/16/2026".into(),
      ..Note::default()
    }
  }

  #[test]
  fn each_app_has_its_latest_first() {
    let all = [note(3, "a", 30), note(2, "b", 20), note(1, "a", 10)];
    let groups = groups(&all);
    let ids = |g: &Group| g.all.iter().map(|n| n.id).collect::<Vec<_>>();
    assert_eq!(groups.len(), 2);
    assert_eq!((groups[0].app, ids(&groups[0])), ("a", vec![3, 1]));
    assert_eq!((groups[1].app, ids(&groups[1])), ("b", vec![2]));
  }

  #[test]
  fn the_time_gets_coarser() {
    let today = Date {
      year: 2026,
      month: 12,
      day: 17,
    };
    let mut one = note(1, "a", 0);
    one.date = today;
    assert_eq!(since(&one, 30, today), "Now");
    assert_eq!(since(&one, 12 * 60, today), "12 min ago");
    assert_eq!(since(&one, 7200, today), "9:41 AM");
    assert_eq!(since(&one, 7200, Date { day: 18, ..today }), "12/16/2026");
  }
}
