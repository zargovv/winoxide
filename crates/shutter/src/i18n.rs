//! What Shutter says, in English and Russian.
//!
//! Every string the user reads is a field of [`Text`]: a language that misses
//! one doesn't compile. [`tr`] is the current language's table; anything
//! that changes with a number or a thing (a count, a tool, a target) is a
//! function here, so word order and plural forms stay the language's own.
//! Keys (`PrtSc`, `Ctrl+Z`), file names and the app's name are not
//! translated.

use std::sync::atomic::{AtomicU8, Ordering};

use shutter_core::doc::{CursorLook, Tool};
use shutter_core::settings::Language;

/// A language Shutter speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
  En,
  Ru,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

impl Lang {
  /// The language for a setting: the system's for `System`.
  #[must_use]
  pub fn for_setting(setting: Language) -> Self {
    match setting {
      Language::System => crate::platform::system_language(),
      Language::English => Lang::En,
      Language::Russian => Lang::Ru,
    }
  }

  /// From a BCP 47 / POSIX locale name (`ru-RU`, `ru_RU.UTF-8`): Russian
  /// for Russian, English for anything else.
  #[must_use]
  #[cfg_attr(
    all(target_os = "windows", not(test)),
    expect(dead_code, reason = "Windows reads a language id")
  )]
  pub fn from_locale(name: &str) -> Self {
    if name.to_ascii_lowercase().starts_with("ru") {
      Lang::Ru
    } else {
      Lang::En
    }
  }
}

/// Speak `lang` from now on (views redraw in it when next drawn).
pub fn set(lang: Lang) {
  CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// The language spoken now.
#[must_use]
pub fn lang() -> Lang {
  if CURRENT.load(Ordering::Relaxed) == Lang::Ru as u8 {
    Lang::Ru
  } else {
    Lang::En
  }
}

/// The current language's strings.
#[must_use]
pub fn tr() -> &'static Text {
  match lang() {
    Lang::En => &EN,
    Lang::Ru => &RU,
  }
}

/// Every string the user reads.
#[derive(Debug)]
pub struct Text {
  // The menu.
  pub frame_something: &'static str,
  pub frame_in_3: &'static str,
  pub take_screen: &'static str,
  pub same_area: &'static str,
  pub record: &'static str,
  pub stop_recording: &'static str,
  pub recent: &'static str,
  pub open_folder: &'static str,
  pub settings: &'static str,
  // Recent pictures.
  pub roll_hint: &'static str,
  // Settings.
  pub after_taking: &'static str,
  pub keep_editing: &'static str,
  pub copy_and_close: &'static str,
  pub keep_in: &'static str,
  pub folder_pictures: &'static str,
  pub folder_temporary: &'static str,
  pub folder_choose: &'static str,
  pub folder_prompt: &'static str,
  pub forget_after: &'static str,
  pub never: &'static str,
  pub days_30: &'static str,
  pub days_7: &'static str,
  pub day_1: &'static str,
  pub format: &'static str,
  pub language: &'static str,
  pub language_system: &'static str,
  pub pointer_in_pictures: &'static str,
  pub loupe: &'static str,
  pub snap_without_ctrl: &'static str,
  pub shortcuts: &'static str,
  /// A shortcut field listening, and its card's keys.
  pub press_keys: &'static str,
  pub no_shortcut: &'static str,
  pub cancel_shortcut: &'static str,
  pub default_shortcut: &'static str,
  /// What a shortcut costs (asked before it is taken).
  pub shortcut_alone: &'static str,
  pub shortcut_windows: &'static str,
  pub use_anyway: &'static str,
  pub pick_another: &'static str,
  /// Why a shortcut is refused.
  pub shortcut_never: &'static str,
  pub shortcut_unknown: &'static str,
  /// Before the action that already has it: "Already: Take this screen".
  pub shortcut_taken: &'static str,
  // Recording.
  pub recordings: &'static str,
  pub pointer_in_films: &'static str,
  /// Before the number of pictures: "30 a second".
  pub a_second: &'static str,
  pub record_this: &'static str,
  /// The hint while framing: "Click record it".
  pub record_it: &'static str,
  pub pause: &'static str,
  pub go_on: &'static str,
  pub stop: &'static str,
  pub sound_on: &'static str,
  pub sound_off: &'static str,
  pub microphone_on: &'static str,
  pub microphone_off: &'static str,
  pub no_microphone: &'static str,
  pub finishes: &'static str,
  pub play: &'static str,
  pub edit: &'static str,
  pub show_file: &'static str,
  pub close: &'static str,
  pub not_recorded: &'static str,
  /// Why, if the program that records just ended.
  pub recorder_gone: &'static str,
  // The dock.
  pub adjust: &'static str,
  pub undo: &'static str,
  pub redo: &'static str,
  pub save_as: &'static str,
  pub done: &'static str,
  pub copy_words: &'static str,
  pub reading: &'static str,
  pub nothing_said: &'static str,
  pub no_reader: &'static str,
  pub right_click_style: &'static str,
  pub label: &'static str,
  pub fill: &'static str,
  pub shadow: &'static str,
  pub width: &'static str,
  pub stroke: &'static str,
  pub corners: &'static str,
  pub size: &'static str,
  pub cell_size: &'static str,
  pub strength: &'static str,
  pub font: &'static str,
  pub presets: &'static str,
  /// Before a tool's key: "key T".
  pub key: &'static str,
  // The hint strip: (key, what it does).
  pub click: &'static str,
  pub take_it: &'static str,
  pub drag: &'static str,
  pub own_frame: &'static str,
  pub scroll: &'static str,
  pub bigger_smaller: &'static str,
  pub ctrl_scroll: &'static str,
  pub zoom: &'static str,
  pub cancel: &'static str,
  pub constrain: &'static str,
  pub from_centre: &'static str,
  pub space: &'static str,
  pub move_it: &'static str,
  pub snap: &'static str,
  pub no_snapping: &'static str,
  // The overlay.
  pub type_here: &'static str,
  pub part: &'static str,
  pub window: &'static str,
  pub screen: &'static str,
  pub all_screens: &'static str,
  #[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "read by Windows-only code")
  )]
  pub taskbar: &'static str,
  // Notifications and the tray.
  pub ready: &'static str,
  pub copied: &'static str,
  pub not_copied: &'static str,
  pub not_kept: &'static str,
  pub not_saved: &'static str,
  #[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "read by Windows-only code")
  )]
  pub clipboard_busy: &'static str,
  #[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "read by Windows-only code")
  )]
  pub clipboard_memory: &'static str,
}

pub static EN: Text = Text {
  frame_something: "Frame something",
  frame_in_3: "Frame in 3 seconds",
  take_screen: "Take this screen",
  same_area: "Same area again",
  record: "Record something",
  stop_recording: "Stop recording",
  recent: "Recent pictures",
  open_folder: "Open the folder",
  settings: "Settings",
  roll_hint: "Click to copy · double-click to open · right-click to show",
  after_taking: "After taking a picture",
  keep_editing: "Keep editing",
  copy_and_close: "Copy and close",
  keep_in: "Keep pictures in",
  folder_pictures: "Pictures",
  folder_temporary: "Temporary",
  folder_choose: "Choose…",
  folder_prompt: "Keep pictures here",
  forget_after: "Forget them after",
  never: "Never",
  days_30: "30 days",
  days_7: "7 days",
  day_1: "1 day",
  format: "Format",
  language: "Language",
  language_system: "System",
  pointer_in_pictures: "Put the pointer in pictures",
  loupe: "Pixel loupe",
  snap_without_ctrl: "Snap without Ctrl",
  shortcuts: "Shortcuts",
  press_keys: "Press keys",
  no_shortcut: "None",
  cancel_shortcut: "Cancel",
  default_shortcut: "Default",
  shortcut_alone: "Every other app loses this key",
  shortcut_windows: "This is Windows' own: it stops working everywhere",
  use_anyway: "Use anyway",
  pick_another: "Pick another",
  shortcut_never: "Windows never lets go of this one",
  shortcut_unknown: "This key can't be taken from anywhere",
  shortcut_taken: "Already used for",
  recordings: "Recordings",
  pointer_in_films: "Show the pointer",
  a_second: "a second",
  record_this: "Record this",
  record_it: "record it",
  pause: "Pause",
  go_on: "Go on",
  stop: "Stop",
  sound_on: "The computer's sound is recorded",
  sound_off: "The computer's sound isn't recorded",
  microphone_on: "The microphone is recorded",
  microphone_off: "The microphone isn't recorded",
  no_microphone: "No microphone",
  finishes: "Putting it together…",
  play: "Play",
  edit: "Edit",
  show_file: "Show in its folder",
  close: "Close",
  not_recorded: "Not recorded",
  recorder_gone: "the recorder stopped working",
  adjust: "Adjust",
  undo: "Undo",
  redo: "Redo",
  save_as: "Save as…",
  done: "Done",
  copy_words: "Copy the text",
  reading: "Reading…",
  nothing_said: "There is no text here",
  no_reader: "Windows can't read text in your languages. More are in its settings, under Language & region.",
  right_click_style: "right-click for its style",
  label: "Label",
  fill: "Fill",
  shadow: "Shadow",
  width: "Width",
  stroke: "Stroke",
  corners: "Corners",
  size: "Size",
  cell_size: "Cell size",
  strength: "Strength",
  font: "Font",
  presets: "Presets",
  key: "key",
  click: "Click",
  take_it: "take it",
  drag: "Drag",
  own_frame: "your own frame",
  scroll: "Scroll",
  bigger_smaller: "bigger · smaller",
  ctrl_scroll: "Ctrl+Scroll",
  zoom: "zoom",
  cancel: "cancel",
  constrain: "constrain",
  from_centre: "from the center",
  space: "Space",
  move_it: "move it",
  snap: "snap",
  no_snapping: "no snapping",
  type_here: "Type…",
  part: "Part",
  window: "Window",
  screen: "Screen",
  all_screens: "All screens",
  taskbar: "Taskbar",
  ready: "Shutter is ready",
  copied: "Copied",
  not_copied: "Not copied",
  not_kept: "Couldn't keep the picture",
  not_saved: "Couldn't save",
  clipboard_busy: "the clipboard is busy",
  clipboard_memory: "could not lock clipboard memory",
};

pub static RU: Text = Text {
  frame_something: "Снять область",
  frame_in_3: "Снять через 3 секунды",
  take_screen: "Снять весь экран",
  same_area: "Та же область",
  record: "Записать видео",
  stop_recording: "Остановить запись",
  recent: "Недавние снимки",
  open_folder: "Открыть папку",
  settings: "Настройки",
  roll_hint: "Щелчок — копировать · двойной — открыть · правый — в папке",
  after_taking: "После снимка",
  keep_editing: "Редактировать",
  copy_and_close: "Копировать и закрыть",
  keep_in: "Папка для снимков",
  folder_pictures: "Изображения",
  folder_temporary: "Временная",
  folder_choose: "Другая…",
  folder_prompt: "Хранить снимки здесь",
  forget_after: "Хранить снимки",
  never: "Всегда",
  days_30: "30 дней",
  days_7: "7 дней",
  day_1: "1 день",
  format: "Формат",
  language: "Язык",
  language_system: "Системный",
  pointer_in_pictures: "Курсор на снимках",
  loupe: "Пиксельная лупа",
  snap_without_ctrl: "Прилипание без Ctrl",
  shortcuts: "Сочетания клавиш",
  press_keys: "Нажмите клавиши",
  no_shortcut: "Нет",
  cancel_shortcut: "Отмена",
  default_shortcut: "По умолчанию",
  shortcut_alone: "Другие приложения потеряют эту клавишу",
  shortcut_windows: "Это сочетание Windows: оно перестанет работать везде",
  use_anyway: "Всё равно назначить",
  pick_another: "Выбрать другое",
  shortcut_never: "Windows не отдаёт это сочетание",
  shortcut_unknown: "Эту клавишу нельзя занять везде",
  shortcut_taken: "Уже занято:",
  recordings: "Запись видео",
  pointer_in_films: "Показывать курсор",
  a_second: "в секунду",
  record_this: "Записать это",
  record_it: "записать",
  pause: "Пауза",
  go_on: "Продолжить",
  stop: "Стоп",
  sound_on: "Звук компьютера записывается",
  sound_off: "Звук компьютера не записывается",
  microphone_on: "Микрофон записывается",
  microphone_off: "Микрофон не записывается",
  no_microphone: "Микрофона нет",
  finishes: "Собираю файл…",
  play: "Воспроизвести",
  edit: "Редактировать",
  show_file: "Показать в папке",
  close: "Закрыть",
  not_recorded: "Не записано",
  recorder_gone: "программа записи перестала работать",
  adjust: "Рамка",
  undo: "Отменить",
  redo: "Повторить",
  save_as: "Сохранить как…",
  done: "Готово",
  copy_words: "Скопировать текст",
  reading: "Читаю…",
  nothing_said: "Текста здесь нет",
  no_reader: "Windows не умеет читать текст на ваших языках. Добавить можно в её параметрах: «Язык и регион».",
  right_click_style: "правый щелчок — стиль",
  label: "Подложка",
  fill: "Заливка",
  shadow: "Тень",
  width: "Ширина",
  stroke: "Толщина",
  corners: "Углы",
  size: "Размер",
  cell_size: "Ячейка",
  strength: "Сила",
  font: "Шрифт",
  presets: "Наборы",
  key: "клавиша",
  click: "Щелчок",
  take_it: "снять",
  drag: "Тяните",
  own_frame: "своя рамка",
  scroll: "Колесо",
  bigger_smaller: "больше · меньше",
  ctrl_scroll: "Ctrl+Колесо",
  zoom: "масштаб",
  cancel: "отмена",
  constrain: "пропорции",
  from_centre: "от центра",
  space: "Пробел",
  move_it: "сдвинуть",
  snap: "прилипание",
  no_snapping: "без прилипания",
  type_here: "Текст…",
  part: "Элемент",
  window: "Окно",
  screen: "Экран",
  all_screens: "Все экраны",
  taskbar: "Панель задач",
  ready: "Shutter готов",
  copied: "Скопировано",
  not_copied: "Не скопировано",
  not_kept: "Не удалось сохранить снимок",
  not_saved: "Не удалось сохранить файл",
  clipboard_busy: "буфер обмена занят",
  clipboard_memory: "не удалось получить память буфера обмена",
};

/// "12 pictures", with the language's plural forms.
#[must_use]
pub fn pictures(n: usize) -> String {
  match lang() {
    Lang::En if n == 1 => "1 picture".into(),
    Lang::En => format!("{n} pictures"),
    Lang::Ru => format!("{n} {}", ru_plural(n, "снимок", "снимка", "снимков")),
  }
}

/// The first-run notice: the keys that frame something (`PrtSc`), if there
/// are any, and where Shutter lives.
#[must_use]
pub fn ready_body(keys: &str) -> String {
  match (lang(), keys.is_empty()) {
    (Lang::En, false) => {
      format!("Press {keys} to frame anything. Shutter is in Winoxide's menu.")
    }
    (Lang::En, true) => "Shutter is in Winoxide's menu.".into(),
    (Lang::Ru, false) => {
      format!("Нажмите {keys}, чтобы снять что угодно. Shutter — в меню Winoxide.")
    }
    (Lang::Ru, true) => "Shutter — в меню Winoxide.".into(),
  }
}

/// Recent pictures, none yet: the keys that take one, if there are any.
#[must_use]
pub fn roll_empty(keys: &str) -> String {
  match (lang(), keys.is_empty()) {
    (Lang::En, false) => format!("Nothing yet. Press {keys}."),
    (Lang::En, true) => "Nothing yet.".into(),
    (Lang::Ru, false) => format!("Пока пусто. Нажмите {keys}."),
    (Lang::Ru, true) => "Пока пусто.".into(),
  }
}

/// Russian plural forms: one (1, 21, 101), few (2–4, 22–24), many (the rest,
/// 11–14 included).
#[must_use]
pub fn ru_plural(
  n: usize,
  one: &'static str,
  few: &'static str,
  many: &'static str,
) -> &'static str {
  match (n % 10, n % 100) {
    (_, 11..=14) => many,
    (1, _) => one,
    (2..=4, _) => few,
    _ => many,
  }
}

/// A tool's name.
#[must_use]
pub fn tool(t: Tool) -> &'static str {
  match lang() {
    Lang::En => t.name(),
    Lang::Ru => match t {
      Tool::Rect => "Прямоугольник",
      Tool::Ellipse => "Эллипс",
      Tool::Line => "Линия",
      Tool::Arrow => "Стрелка",
      Tool::Pen => "Карандаш",
      Tool::Marker => "Маркер",
      Tool::Text => "Текст",
      Tool::Step => "Нумерация",
      Tool::Blur => "Размытие",
      Tool::Pixelate => "Пикселизация",
      Tool::Erase => "Стереть",
      Tool::Cover => "Скрыть",
      Tool::Cursor => "Курсор",
      Tool::Measure => "Линейка",
    },
  }
}

/// The text was copied: so many words of it.
#[must_use]
pub fn words_copied(n: usize) -> String {
  match lang() {
    Lang::En if n == 1 => "Copied 1 word".into(),
    Lang::En => format!("Copied {n} words"),
    Lang::Ru => {
      let words = ru_plural(n, "слово", "слова", "слов");
      format!("Скопировано: {n} {words}")
    }
  }
}

/// A recording is kept, and on the clipboard: how long it is, and how large.
#[must_use]
pub fn recorded(long: &str, bytes: u64) -> String {
  let mb = bytes as f64 / 1_048_576.0;
  let digits = usize::from(mb < 10.0);
  match lang() {
    Lang::En => format!("Copied  ·  {long}  ·  {mb:.digits$} MB"),
    Lang::Ru => {
      let mb = format!("{mb:.digits$}").replace('.', ",");
      format!("Скопировано  ·  {long}  ·  {mb} МБ")
    }
  }
}

/// A cursor look's name.
#[must_use]
pub fn look(l: CursorLook) -> &'static str {
  match lang() {
    Lang::En => l.name(),
    Lang::Ru => match l {
      CursorLook::Own => "Ваш",
      CursorLook::Arrow => "Стрелка",
      CursorLook::Hand => "Рука",
      CursorLook::Beam => "Текст",
    },
  }
}

#[cfg(test)]
mod tests {
  use super::{Lang, ready_body, roll_empty, ru_plural};

  #[test]
  fn the_keys_are_named_if_there_are_any() {
    for text in [ready_body, roll_empty] {
      assert!(text("Ctrl+PrtSc").contains("Ctrl+PrtSc"));
      assert!(!text("").contains("  "));
    }
  }

  #[test]
  fn russian_counts_take_the_right_form() {
    let form = |n| ru_plural(n, "снимок", "снимка", "снимков");
    assert_eq!(form(1), "снимок");
    assert_eq!(form(21), "снимок");
    assert_eq!(form(3), "снимка");
    assert_eq!(form(24), "снимка");
    assert_eq!(form(5), "снимков");
    assert_eq!(form(11), "снимков");
    assert_eq!(form(12), "снимков");
    assert_eq!(form(114), "снимков");
    assert_eq!(form(0), "снимков");
  }

  #[test]
  fn locales_pick_russian_only_for_russian() {
    assert_eq!(Lang::from_locale("ru-RU"), Lang::Ru);
    assert_eq!(Lang::from_locale("ru_RU.UTF-8"), Lang::Ru);
    assert_eq!(Lang::from_locale("en-GB"), Lang::En);
    assert_eq!(Lang::from_locale(""), Lang::En);
  }
}
