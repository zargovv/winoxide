//! The day in words and the month it is in, above the clock. The wheel turns
//! the months.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, ScrollEvent,
  SharedString, StatefulInteractiveElement as _, Styled as _, Transformation, div, px, radians,
};
use lithe::widgets::icon;
use lithe::{hp, interactive, layer, mix, press_scale, swap_style};
use look::Theme;

use crate::bar::View;
use crate::draw::{NAME, SMALL};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::sys::{self, Date, Panel};

const DAY: f32 = 40.0;
const MONTH: f32 = 36.0;
const NAMES: f32 = 24.0;
const CELL: f32 = 33.0;
const WEEKS: usize = 6;
const GRID: f32 = NAMES + CELL * WEEKS as f32;
/// The wheel goes this far for a month.
const NOTCH: f32 = 60.0;

/// Days since a Monday long ago.
fn days(Date { year, month, day }: Date) -> i64 {
  // A year that begins in March has its leap day at the end.
  let year = i64::from(year) - i64::from(month <= 2);
  let (era, of) = (year.div_euclid(400), year.rem_euclid(400));
  let month = (i64::from(month) + 9) % 12;
  let day = (153 * month + 2) / 5 + i64::from(day) - 1;
  // 1 March of year 0 was a Wednesday.
  era * 146_097 + of * 365 + of / 4 - of / 100 + day + 2
}

/// How many months it is since the year 0, and back.
fn nth(date: Date) -> i64 {
  i64::from(date.year) * 12 + i64::from(date.month) - 1
}

fn first_of(nth: i64) -> Date {
  Date {
    year: nth.div_euclid(12) as i32,
    month: nth.rem_euclid(12) as u32 + 1,
    day: 1,
  }
}

/// The days a month is shown with, week by week, and whether each is its own.
/// `starts`: the day a week begins with, from Monday.
fn grid(month: i64, starts: u32) -> Vec<(u32, bool)> {
  let (first, next) = (days(first_of(month)), days(first_of(month + 1)));
  let before = days(first_of(month - 1));
  let from = first - (first - i64::from(starts)).rem_euclid(7);
  let each = (from..).take(WEEKS * 7).map(|day| {
    let (since, own) = if day < first {
      (before, false)
    } else if day < next {
      (first, true)
    } else {
      (next, false)
    };
    ((day - since) as u32 + 1, own)
  });
  each.collect()
}

impl View {
  pub(crate) fn day_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let now = &self.state.read(cx).now;
    let (today, words) = (now.today, now.day.clone());
    let day = div()
      .h(px(DAY))
      .px(px(10.))
      .flex()
      .items_center()
      .text_size(px(NAME + 2.0))
      .child(div().truncate().child(words));
    let shown = nth(today) + i64::from(self.month);
    let notices = self.line(
      "notices",
      "Windows' own notifications".into(),
      t,
      cx,
      || {
        sys::open_panel(Panel::Notifications);
      },
    );
    let end = self.line("day", "Date and time settings".into(), t, cx, || {
      sys::open_page("ms-settings:dateandtime");
    });
    vec![
      row("day", DAY, day.into_any_element()),
      row("month", MONTH, self.month_row(shown, t, cx)),
      row("grid", GRID, self.weeks(shown, today, t, cx)),
      ruled("notices", LINE, notices, t),
      row("day.end", LINE, end),
    ]
  }

  pub(crate) fn turn_month(&mut self, by: i32, cx: &mut Context<Self>) {
    self.turned = by.signum() as f32;
    self.month = (self.month + by).clamp(-1200, 1200);
    cx.notify();
  }

  /// Its name leads back to today's.
  fn month_row(&mut self, shown: i64, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let Date { year, month, .. } = first_of(shown);
    let name = sys::month(year, month);
    let (hover, press) = hp(self, "month:now");
    let words = layer(div().child(name)).scale(press_scale(press, 0.04));
    let name = div()
      .id("month:now")
      .h(px(28.))
      .px(px(10.))
      .rounded(px(7.))
      .flex()
      .items_center()
      .text_size(px(NAME))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(words)
      .on_click(cx.listener(|v, _, _, cx| v.turn_month(-v.month, cx)));
    let name = interactive("month:now", name, cx);
    let ways = [("month:up", -1), ("month:down", 1)].map(|(key, by)| {
      let (hover, press) = hp(self, key);
      // The chevron looks to the right.
      let way = std::f32::consts::FRAC_PI_2 * by as f32;
      let sign = icon("chevron", 12.0, mix(t.dim, t.text, hover))
        .with_transformation(Transformation::rotate(radians(way)));
      let button = div()
        .id(SharedString::from(key))
        .size(px(28.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
        .child(layer(sign).scale(press_scale(press, 0.12)))
        .on_click(cx.listener(move |v, _, _, cx| v.turn_month(by, cx)));
      interactive(key, button, cx)
    });
    div()
      .h(px(MONTH))
      .flex()
      .items_center()
      .child(name)
      .child(div().flex_1())
      .children(ways)
      .into_any_element()
  }

  fn weeks(&mut self, shown: i64, today: Date, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let (names, starts) = sys::week();
    let cell = || {
      let cell = div().flex_none().w(px(INNER / 7.0)).flex().items_center();
      cell.justify_center().text_size(px(SMALL))
    };
    let heads = (0..7).map(|i| {
      let name = names[(i + starts as usize) % 7].clone();
      cell().h(px(NAMES)).text_color(t.dim).child(name)
    });
    let heads = div().flex().children(heads);
    let reduced = self.m.reduced();
    let layers = self.m.swap("month", shown as u64);
    let layers = layers.into_iter().map(|l| {
      let month = l.id as i64;
      let each = grid(month, starts).into_iter().map(|(day, own)| {
        let is = own && month == nth(today) && day == today.day;
        let ink = match (is, own) {
          (true, _) => t.on_accent(),
          (_, true) => t.text,
          _ => t.faint,
        };
        let mut mark = div().size(px(28.)).rounded_full().flex();
        if is {
          mark = mark.bg(t.accent);
        }
        let mark = mark.items_center().justify_center().text_color(ink);
        cell().h(px(CELL)).child(mark.child(day.to_string()))
      });
      let style = swap_style(l, reduced);
      // What comes, comes from where its month lies.
      let way = match month.cmp(&shown) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Greater => 1.0,
        std::cmp::Ordering::Equal => self.turned,
      };
      let off = if reduced {
        0.0
      } else {
        way * (1.0 - l.presence) * 14.0
      };
      let all = div().absolute().inset_0().flex().flex_wrap().children(each);
      layer(all)
        .opacity(style.opacity)
        .blur(style.blur * 0.4)
        .offset(0.0, off)
    });
    let layers: Vec<_> = layers.collect();
    div()
      .id("weeks")
      .h(px(GRID))
      .child(heads)
      .child(div().relative().h(px(CELL * WEEKS as f32)).children(layers))
      .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
        v.rolled += f32::from(e.delta.pixel_delta(px(20.)).y);
        let by = (v.rolled / NOTCH) as i32;
        if by != 0 {
          v.rolled -= by as f32 * NOTCH;
          v.turn_month(-by, cx);
        }
      }))
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn date(year: i32, month: u32, day: u32) -> Date {
    Date { year, month, day }
  }

  #[test]
  fn days_have_their_names() {
    let from_monday = |d| days(d).rem_euclid(7);
    assert_eq!(from_monday(date(2026, 12, 17)), 3, "a Thursday");
    assert_eq!(from_monday(date(2000, 2, 29)), 1, "a Tuesday");
    assert_eq!(from_monday(date(1970, 1, 1)), 3, "a Thursday");
    assert_eq!(days(date(2024, 3, 1)) - days(date(2024, 2, 28)), 2);
    assert_eq!(days(date(2100, 3, 1)) - days(date(2100, 2, 28)), 1);
  }

  #[test]
  fn a_month_is_there_with_whole_weeks() {
    let december = nth(date(2026, 12, 17));
    assert_eq!(first_of(december), date(2026, 12, 1));
    assert_eq!(first_of(december + 1), date(2027, 1, 1));
    // The 1st is a Tuesday.
    let monday = grid(december, 0);
    assert_eq!(monday[..3], [(30, false), (1, true), (2, true)]);
    assert_eq!(monday[31..33], [(31, true), (1, false)]);
    let sunday = grid(december, 6);
    assert_eq!(sunday[..3], [(29, false), (30, false), (1, true)]);
    assert_eq!(monday.iter().filter(|(_, own)| *own).count(), 31);
  }

  #[test]
  fn it_fits_above_the_bar() {
    let most = 16.0 + DAY + MONTH + GRID + crate::panel::RULE + LINE * 2.0;
    assert!(most < 480.0, "{most}");
  }
}
