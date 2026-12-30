//! Elsewhere there is no taskbar to replace: the bar can be built and its
//! parts tested, and that is all.

use async_channel::Sender as Events;
use gpui::{Bounds, Point};

use super::{End, Event, Links, Mode, Now, Panel, Radio};
use crate::apps::App;
use crate::jump::{Group, Jump};
use crate::media::Ask;
use crate::mica::Paper;
use crate::notice::Press;

pub struct Aside;

#[derive(Clone)]
pub struct Tell;

impl Aside {
  pub fn put(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn tell(&self) -> Tell {
    Tell
  }
  pub fn lend(&self) {}
  pub fn reserve(&self, _places: Vec<(isize, Bounds<f32>)>) {}
  pub fn end(self) {}
}

pub fn put_back() {}
pub fn put_back_by(_process: u32) {}

pub struct Live;

impl Live {
  pub fn of(_id: isize, _owner: isize) -> Option<Self> {
    None
  }
  pub fn shape(&self) -> Option<f32> {
    None
  }
  pub fn place(&mut self, _at: Bounds<f32>, _part: Bounds<f32>, _seen: f32) {}
}

pub struct Watch;

impl Drop for Watch {
  fn drop(&mut self) {}
}

impl Watch {
  pub fn start(_events: Events<Event>, _bars: Tell) -> std::io::Result<Self> {
    Ok(Self)
  }
}

pub struct Sound;

impl Sound {
  pub fn start(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn step(&self, _by: f32) {}
  pub fn mute(&self) {}
  pub fn set(&self, _to: f32) {}
  pub fn set_voice(&self, _id: &str, _to: f32) {}
  pub fn hush(&self, _id: &str, _on: bool) {}
  pub fn watch(&self, _on: bool) {}
}

pub struct Player;

impl Player {
  pub fn start(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn ask(&self, _source: &str, _what: Ask) {}
}

#[must_use]
pub fn now() -> Now {
  Now::default()
}

pub fn keep_out_of_focus(_id: isize) {}
pub fn let_through(_id: isize) {}
pub fn under_ours(_id: isize, _bars: &[isize]) {}
pub fn forward(_id: isize) -> bool {
  true
}
pub fn minimize(_id: isize) {}

pub fn type_with(_window: isize, _layout: isize) -> Result<(), String> {
  Ok(())
}

pub fn close(_id: isize) -> Result<(), String> {
  Ok(())
}

pub fn launch(_app: &str, _program: &str) -> Result<(), String> {
  Ok(())
}

pub fn open_panel(_panel: Panel) {}
pub fn pick_output() {}
pub fn open_page(_page: &str) {}

pub struct Linked;

impl Linked {
  pub fn start(_last: Links, _events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn turn(&self, _radio: Radio, _on: bool) {}
  pub fn run_at(&self, _mode: Mode) {}
  pub fn connect(&self, _id: u128, _on: bool) {}
}

#[must_use]
pub fn apps() -> Vec<App> {
  Vec::new()
}

#[must_use]
pub fn jumps(_app: &str, _program: &str) -> Vec<Group> {
  Vec::new()
}

pub fn jump_to(_jump: &Jump, _program: &str) -> Result<(), String> {
  Ok(())
}

pub fn launch_as_admin(_id: &str) -> Result<(), String> {
  Ok(())
}

/// Whether hibernating can be asked for.
#[must_use]
pub fn can_hibernate() -> bool {
  false
}

pub fn end_session(_how: End) -> Result<(), String> {
  Ok(())
}

pub struct Listener;

impl Listener {
  pub fn start(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn open(&self, _on: bool) {}
  pub fn remove(&self, _ids: Vec<u32>) {}
}

#[must_use]
pub fn hour(hour: u32) -> String {
  format!("{hour}:00")
}

#[must_use]
pub fn fahrenheit() -> bool {
  false
}

#[must_use]
pub fn fetch(_address: String) -> async_channel::Receiver<Result<String, String>> {
  async_channel::bounded(1).1
}

#[must_use]
pub fn month(year: i32, month: u32) -> String {
  format!("{year}-{month:02}")
}

#[must_use]
pub fn week() -> ([String; 7], u32) {
  let names = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
  (names.map(Into::into), 0)
}

#[must_use]
pub fn paper(_screen: Bounds<f32>, _all: Bounds<f32>) -> Option<Paper> {
  None
}

#[must_use]
pub fn around(screens: &[Bounds<f32>]) -> Bounds<f32> {
  screens.first().copied().unwrap_or_default()
}

pub struct Network;

impl Network {
  #[must_use]
  pub fn start(_events: Events<Event>) -> Self {
    Self
  }
}

#[derive(Clone, Copy)]
pub struct Nudge;

pub fn press_button(_window: isize, _id: u32) -> Result<(), String> {
  Ok(())
}

pub fn watch_tray(_tray: Option<Nudge>) {}

pub struct Tray;

impl Tray {
  pub fn start(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn nudge(&self) -> Nudge {
    Nudge
  }
  pub fn press(&self, _: u64, _: Press, _: Point<f32>, _: Bounds<f32>) -> Result<(), String> {
    Ok(())
  }
}

pub struct TabKey;

impl TabKey {
  pub fn start(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn ask(_on: bool, _game: bool) {}
  pub fn answer() {}
  pub fn done(_time: u32) {}
}

impl Drop for TabKey {
  fn drop(&mut self) {}
}

#[must_use]
pub fn alt_held() -> bool {
  false
}

pub struct WinKey;

impl WinKey {
  pub fn start(_events: Events<Event>) -> std::io::Result<Self> {
    Ok(Self)
  }
  pub fn ask(_start: bool, _digits: bool) {}
}

impl Drop for WinKey {
  fn drop(&mut self) {}
}

#[must_use]
pub fn papered() -> Option<std::time::SystemTime> {
  None
}

// Dropping them means something on Windows.
impl Drop for Player {
  fn drop(&mut self) {}
}
impl Drop for Network {
  fn drop(&mut self) {}
}
impl Drop for Tray {
  fn drop(&mut self) {}
}
