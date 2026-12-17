//! The notifications, app by app: the latest of each, and the rest on demand.
//! They are Windows' own: what is taken away here is gone there too.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, img, px,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, layer, mix, press_scale, scroll_area, smooth};
use look::Theme;

use crate::bar::View;
use crate::draw::{NAME, SMALL, beside, on};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::state::ICON;
use crate::sys::{self, Date, Note};

const HEAD: f32 = 40.0;
/// As tall as makes the panel the calendar's height: it doesn't change with
/// what comes.
const LIST: f32 = 292.0;
const FACE: f32 = 18.0;
/// Between two cards.
const GAP: f32 = 6.0;

/// What the list shows: also what was just taken away, until it has left.
#[derive(Default)]
pub struct Listed {
  notes: Vec<Note>,
  /// It was on the screen before: what comes or goes now is seen to.
  known: bool,
  /// It is drawn in this frame.
  drawn: bool,
}

impl Listed {
  /// After a frame. Not drawn, it begins anew the next time.
  pub fn settle(&mut self) {
    if std::mem::take(&mut self.drawn) {
      self.known = true;
    } else {
      *self = Self::default();
    }
  }
}

/// What there is now, with what was `before` and is gone still in its place.
fn merged(before: &[Note], now: &[Note]) -> Vec<Note> {
  let mut all = now.to_vec();
  for (i, old) in before.iter().enumerate() {
    if all.iter().any(|n| n.id == old.id) {
      continue;
    }
    let after = i.checked_sub(1).and_then(|i| before.get(i));
    let after = after.and_then(|a| all.iter().position(|n| n.id == a.id));
    all.insert(after.map_or(0, |at| at + 1), old.clone());
  }
  all
}

/// What the cards have in common.
struct Time<'a> {
  now: i64,
  today: Date,
  seen: i64,
  /// The notifications that are there, not on their way out.
  there: &'a HashSet<u32>,
  known: bool,
}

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
    let clear = self.m.spring("notes.some", on(some), SpringCfg::SNAPPY);
    let clear = (clear > 0.01).then(|| {
      let all = layer(self.clear_all(t, cx)).opacity(clear.clamp(0.0, 1.0));
      all.into_any_element()
    });
    let head = div()
      .h(px(HEAD))
      .pl(px(10.))
      .flex()
      .items_center()
      .text_size(px(NAME + 2.0))
      .child(div().flex_1().child("Notifications"))
      .children(clear);
    let list = self.note_list(&notes.all, (today, seen), t, cx);
    // It comes as the last one leaves.
    let empty = self
      .m
      .spring("notes.none", on(!some), SpringCfg::CONTENT)
      .clamp(0.0, 1.0);
    let none = (empty > 0.01).then(|| {
      let words = match notes.allowed {
        Some(true) => "Nothing new",
        Some(false) => "Windows doesn't let apps read them",
        None => "",
      };
      let words = div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .text_color(t.dim)
        .children((!words.is_empty()).then(|| icon("bell", 28.0, t.faint)))
        .child(words);
      layer(words).opacity(empty).scale(0.97 + 0.03 * empty)
    });
    let list = div()
      .relative()
      .w(px(INNER))
      .h(px(LIST))
      .children(none)
      .children(list);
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

  /// The cards, as long as there is one to see.
  fn note_list(
    &mut self,
    all: &[Note],
    (today, seen): (Date, i64),
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Option<AnyElement> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let notes = merged(&self.listed_notes.notes, all);
    let there: HashSet<u32> = all.iter().map(|n| n.id).collect();
    let time = Time {
      now: now.map_or(0, |n| n.as_secs() as i64),
      today,
      seen,
      there: &there,
      known: self.listed_notes.known,
    };
    let mut gone = HashSet::new();
    let mut cards = Vec::new();
    let mut leaving = 0;
    for group in groups(&notes) {
      // What leaves together leaves one after the other.
      let stays = group.all.iter().any(|n| there.contains(&n.id));
      let key = format!("notes:{}", group.app);
      let wait = 0.03 * leaving.min(5) as f32;
      leaving += usize::from(!stays);
      let Some(seen) = self.unfolded(&key, stays, wait, time.known) else {
        for note in &group.all {
          self.m.forget(Key::new(&format!("{key}:{}.fold", note.id)));
        }
        gone.extend(group.all.iter().map(|n| n.id));
        continue;
      };
      let card = self.group(&group, &time, &mut gone, t, cx);
      let card = div().pb(px(GAP)).child(card);
      cards.push(self.folded(&key, card.into_any_element(), (seen, stays)));
    }
    self.listed_notes.notes = notes;
    let kept = |n: &Note| there.contains(&n.id) || !gone.contains(&n.id);
    self.listed_notes.notes.retain(kept);
    self.listed_notes.drawn = true;
    if cards.is_empty() {
      return None;
    }
    let cards = div().w(px(INNER)).flex().flex_col().children(cards);
    let (handle, rails, style) = (self.noted.clone(), self.rails.clone(), beside(t));
    Some(scroll_area(
      self, "notes", &handle, &rails, &style, cx, cards,
    ))
  }

  /// How far something in the list is there: it makes its room as it comes,
  /// and gives it back as it goes. None once it is gone.
  fn unfolded(&mut self, key: &str, there: bool, wait: f32, known: bool) -> Option<f32> {
    let key = Key::new(key).join(".fold");
    let (to, wait) = (on(there), if there { 0.0 } else { wait });
    let seen = if known {
      self.m.delayed_from(key, 0.0, to, SpringCfg::DEFAULT, wait)
    } else {
      self.m.spring(key, to, SpringCfg::DEFAULT)
    };
    if !there && seen < 0.005 {
      self.m.forget(key);
      return None;
    }
    Some(seen.clamp(0.0, 1.0))
  }

  /// As much of it as is `seen`. What leaves goes to the side.
  fn folded(&self, key: &str, el: AnyElement, (seen, there): (f32, bool)) -> AnyElement {
    let name = format!("{key}.fold");
    let tall = self
      .anchors
      .get(&name)
      .map_or(0.0, |b| b.size.height.into());
    let el = div()
      .relative()
      .w(px(INNER))
      .child(el)
      .child(self.anchors.track(name));
    if seen > 0.999 && there {
      return el.flex_none().into_any_element();
    }
    let away = if there || self.m.reduced() {
      0.0
    } else {
      (1.0 - seen) * 40.0
    };
    let el = layer(div().absolute().top_0().left_0().child(el))
      .opacity(smooth(0.15, 0.9, seen))
      .offset(away, 0.0);
    // Nothing that leaves is clicked.
    let cover = (!there).then(|| div().absolute().inset_0().block_mouse_except_scroll());
    div()
      .relative()
      .flex_none()
      .w(px(INNER))
      .h(px(tall * seen))
      .overflow_hidden()
      .child(el)
      .children(cover)
      .into_any_element()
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
  /// Those that have left are added to `gone`.
  fn group(
    &mut self,
    group: &Group,
    time: &Time,
    gone: &mut HashSet<u32>,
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
    let there = |n: &Note| time.there.contains(&n.id);
    // A card that leaves as a whole stays as it was.
    let whole = !group.all.iter().any(|n| there(n));
    let mut each = Vec::new();
    let mut count = 0;
    for note in &group.all {
      let stays = whole || there(note);
      count += usize::from(stays);
      let shows = stays && (opened || count == 1);
      let key_of = format!("{key}:{}", note.id);
      let Some(seen) = self.unfolded(&key_of, shows, 0.0, time.known) else {
        if !stays {
          gone.insert(note.id);
        }
        continue;
      };
      let when = since(note, time.now, time.today);
      let el = self.note(note, &key, when, note.at > time.seen, t, cx);
      each.push(self.folded(&key_of, el, (seen, shows)));
    }
    let key_of = format!("{key}:more");
    let more = self.unfolded(&key_of, count > 1, 0.0, time.known);
    let more = more.map(|seen| {
      let el = self.more(group.app, &key_of, count.max(2) - 1, t, cx);
      self.folded(&key_of, el, (seen, count > 1))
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

  /// Shows all of an app's, or only the latest again.
  fn more(
    &mut self,
    app: &str,
    key: &str,
    count: usize,
    t: &Theme,
    cx: &Context<Self>,
  ) -> AnyElement {
    let words = if self.opened.contains(app) {
      "Show less".to_string()
    } else {
      format!("{count} more")
    };
    let (hover, press) = hp(self, key);
    let app = app.to_string();
    let button = div()
      .id(SharedString::from(key.to_string()))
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
    interactive(key, button, cx).into_any_element()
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
  fn what_is_taken_away_keeps_its_place_while_it_leaves() {
    let ids = |all: &[Note]| all.iter().map(|n| n.id).collect::<Vec<_>>();
    let before = [
      note(4, "a", 4),
      note(3, "b", 3),
      note(2, "c", 2),
      note(1, "d", 1),
    ];
    let now = [note(5, "e", 5), note(4, "a", 4), note(1, "d", 1)];
    assert_eq!(ids(&merged(&before, &now)), [5, 4, 3, 2, 1]);
    assert_eq!(ids(&merged(&before, &[])), [4, 3, 2, 1]);
    assert_eq!(ids(&merged(&[], &now)), [5, 4, 1]);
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
