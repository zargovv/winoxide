# Winoxide and its plugins (steps 1 to 4 built)

One program, `winoxide.exe`, replaces `launcher.exe`, `files.exe` and
`tasks.exe`. What it can do comes as plugins: crates of one shape, built in.

## What was measured

A throwaway build with Explorer and Task Manager in one program, release, one
run each. Memory is private bytes a few seconds after the start; the hang is
Task Manager's window thread put to sleep for 4 s.

| Arrangement | Memory | Explorer while Task Manager hangs |
| --- | --- | --- |
| A process each (88 + 95 MB, and 57 MB for an empty host) | 240 MB | not affected: separate processes |
| One process, one window thread | 122 MB | **hangs too** |
| One process, a window thread each | 137 MB | answers at once |

- Size: 14.4 MB for the one program; the three of today are 37.6 MB.
- Release build after a change to shared code: 71 s for the one program;
  today about as long for *each* of the three.

## Decisions

**1. One process, a window thread per app.** Chosen by the user over a process
per app. What it means:

- An app that hangs doesn't hold up the others. But a stuck thread can't be
  ended safely: getting that app back means restarting Winoxide.
- A crash ends everything. So a small **guard**, `winoxide.exe --guard`, waits
  for the main process and does nothing else. If that dies, the guard puts
  Windows' taskbar back and starts Winoxide again; after two crashes in a row,
  without the plugin that was at work. (Built: as it was after the first crash, without
  anything in the background after the second, then not at all.)
- gpui isn't built to run several applications in a process. It worked for
  seconds in the test; a long run, with windows opened and closed many times,
  comes first in step 1.
- What can hang or crash on others' behalf stays outside, as now: `--work`
  (drags, copying, shell extensions) and `--perform` (admin rights).

**2. Plugins are built in, not loaded from DLLs.** Rust has no stable binary
interface: a DLL would have to come from the same compiler and the same gpui,
and would still crash its host. If others are ever to write plugins, the
messages below can be spoken by any program.

## The shape of a plugin

```rust
pub trait Plugin: Sync {
  /// Id, name, kind, icon, and how its windows are.
  fn about(&self) -> About;
  /// What it can be told from outside, as it is now: data, not views.
  fn controls(&self) -> Vec<Control>;
  /// Remembers what the user did with a control, running or not.
  fn set(&self, control: &'static str, value: Value) -> Result<(), String>;

  // An app, on its own thread:
  fn window(&self, at: Option<At>, more: &More, cx: &mut App) -> Opening;
  fn told(&self, control: &'static str, value: Value, cx: &mut App);

  // A background plugin: its life, on the thread it was given.
  fn run(&self, link: Link);
}

/// `App`: has windows, runs while they are open. Explorer, Task Manager, Viewer.
/// `Background`: runs while it is switched on. Taskbar, Shutter.
pub enum Kind { App, Background }
/// What a control is.
pub enum What { Act(glyph), Switch(bool), Choice(names, which) }
```

- **Controls are data, not views.** The plugin says "a switch, called this, on";
  Winoxide draws it. So the same control fits the tray menu and the taskbar.
- **A control never waits for the plugin's thread.** `controls` and `set` read
  and write the plugin's file, off every window's thread; the plugin's thread is
  told afterwards. A plugin that is off or stuck can still be set.
- **`Link::next`** gives a background plugin what the user touched, and says
  when to stop. It also answers for the plugin, so it is awaited all the time.
  Its thread stays, and switched off and on at once, the next run waits for
  the last one to end. One that ends by itself is told to the user.
- **`Home`** is what a plugin has from Winoxide: a notification, where the icon
  is, its menu at a point, its apps, and a folder
  or a file shown in our Explorer (`Home::show`). Plugins have no tray icons of their own.
- **`Sign`** is what a plugin has going on that should be seen, such as a cursor
  that is kept. The taskbar marks Start with it and says it there; if nobody shows
  signs, the plugin says it in a notification.
- **`About::tool(glyph)`** makes a plugin a tool: it is a button at the menu's edge instead of
  a row among the plugins. An app is opened there. In the background, it is what its first
  control does; such a tool has no switch and always runs, so it has to cost next to nothing.
- **A control that is `live`** is about what the plugin does right now. It is gray
  while the plugin is off; the others are settings and work always.
- **Shortcuts from anywhere** go through `crates/keys`: a plugin claims its own, so
  that no other takes them, and all are still while any field listens for a new one.
  `Plugin::keys` says which there are, for the window under Shortcuts in the menu, and
  `Plugin::assign` remembers another. The plugin's thread then hears the shortcut's id.
  An app only runs while it is open, so Winoxide listens for the Task Manager's itself
  (`sys/win/summon.rs`).
- **`PartOfScreen`** marks a window that belongs to the screen, such as the
  taskbar's and its menus: Shutter hides our other surfaces from its pictures, but not it.
- **A plugin that stops answering** for 2 s after it was asked (the menu
  opening, or a window wanted) is named: in the menu, which then offers to
  restart Winoxide, or in a notification. Nothing asks while nobody looks.
- **Settings**: a file per plugin in `%LOCALAPPDATA%\winoxide`
  (`crates/settings`), and `winoxide.txt` for which background plugins are on.

Explorer, Task Manager and Viewer are apps; the taskbar and Shutter run in the
background. Shutter's keyboard hook needs a thread that does nothing else: one
that is slow to answer delays every key typed in Windows.

## Order

1. **One program.** Done: the launcher is `winoxide.exe`, the apps are
   libraries, and the helpers work as they did. See decisions 14 to 20.
2. **The plugin shape.** Done: Explorer's "Show hidden files" is the first
   control.
3. **Shutter.** Moved in (`crates/shutter`, from commit `7608789` of its own
   repository), off until it is switched on. Its own
   menu is gone: Winoxide's has its actions with their keys, and "Recent
   pictures" and "Settings" are panels in Winoxide's look.
4. **Taskbar.** Built (`crates/taskbar`), off until it is switched on, and tried
   once for 80 s on a real desktop; tray icons, Mica and dragging came after that.
   Winoxide's menu opens from the bar too. The tray
   icon stays: it is hidden with Windows' bar, and needed for notifications and
   the moment the bar is off.

## Opening and closing, many times

Release build, on a Windows desktop of its own that isn't shown, so nothing was
drawn on a screen.

| | Before | After 40 rounds | After 320 rounds |
| --- | --- | --- | --- |
| Private memory | 58 MB | 136 MB | 159 MB |
| Threads | 19 | 31 | 30 |
| Handles | 359 | 904 | 2022 |

- A round opens both apps and closes them: 640 windows, none failed to open or
  close, each there 60 ms after it was asked for (90 at most).
- Asking for a window while the last one is closing lost nothing in 40 rounds.
- With Task Manager's thread suspended, Explorer answered at once and opened
  another window.
- **What is left behind:** two handles per start of an app, a mutex and a
  section named `{2627E361-24E2-4F14-99ED-A20D0685D8DD}_v23_0`, and about 70 KB
  per round. The name is neither in our program nor in the graphics files of
  Windows and NVIDIA that were searched; where it comes from isn't known. If it
  ever matters, an app could keep its gpui application between windows.
- It found two leaks of ours, both harmless while a process ended with its
  window: loops that were detached, and performance counters never closed.

Not tried: days of use, sleep, a lost GPU, screens coming and going.

## Shutter, switched on and off

Release build, on a Windows desktop that isn't shown, with a test picture
instead of the screen.

| | Before | While on | Off again after 25 to 30 rounds |
| --- | --- | --- | --- |
| Private memory | 57 MB | 120 to 140 MB | 66 MB |
| Threads | 20 | about 48 | 24 |

- Opening the overlay took 15 to 35 ms.
- **Open question:** from the third time it was switched on, the first overlay
  waited 2 s. The thread was inside Windows' text input service (`MSCTF`), which
  probably isn't there on a hidden desktop. Not yet tried on the real one.
- Not tried: the real keys, real screens, sleep, screens coming and going.

## The taskbar, switched on and off

Release build, on a Windows desktop that isn't shown, with three screens and
one Explorer window open.

| | On | Off | On | Off |
| --- | --- | --- | --- | --- |
| Private memory | 226 MB | 215 MB | 230 MB | 209 MB |
| Threads | 88 | 54 | 88 | 54 |

- Its four helper threads end every time. The memory of a first run mostly
  stays for the next.
- Ended by force, Winoxide and the bar are back.

## Known limits of what comes later

From what Windows documents; not tried yet.

- **Taskbar.** See [taskbar.md](taskbar.md).
- **CPU temperature.** Windows has no dependable official source; tools that
  show it usually install a kernel driver. That is the kind of risk Winoxide
  avoids, so it stays out until there is a clean way.

## Planned

- **A color picker**, the second tool. Alt and the backtick key at first. The wheel zooms a box under the
  cursor; it shows the color's name and its hex code. How colors are shown and copied is
  chosen for each format.
