# Winoxide and its plugins (steps 1 and 2 done)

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
  without the plugin that was at work. (So far it restarts, and gives up after
  two in a row. Leaving one out comes with Shutter, the first that runs by
  itself.)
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
  fn window(&self, at: Option<PathBuf>, more: &More, cx: &mut App) -> Opening;
  fn told(&self, control: &'static str, value: Value, cx: &mut App);

  // A background plugin: its life, on the thread it was given.
  fn run(&self, link: &Link);
}

/// `App`: has windows, runs while they are open. Explorer, Task Manager.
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
  Switched off and on at once, the next run waits for the last one to end.
- **A plugin that stops answering** for 2 s after it was asked (the menu
  opening, or a window wanted) is named: in the menu, which then offers to
  restart Winoxide, or in a notification. Nothing asks while nobody looks.
- **Settings**: a file per plugin in `%LOCALAPPDATA%\winoxide`
  (`crates/settings`), and `winoxide.txt` for which background plugins are on.

Explorer and Task Manager are apps; the taskbar and Shutter run in the
background. Shutter's keyboard hook needs a thread that does nothing else: one
that is slow to answer delays every key typed in Windows.

## Order

1. **One program.** Done: the launcher is `winoxide.exe`, the apps are
   libraries, and the helpers work as they did. See decisions 14 to 20.
2. **The plugin shape.** Done: Explorer's "Show hidden files" is the first
   control. No background plugin exists yet: that part is covered by tests only.
3. **Shutter** moves in, then its interface is revised.
4. **Taskbar.** Switched on, the tray icon goes and its menu moves there.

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

## Known limits of what comes later

From what Windows documents; not tried yet.

- **Taskbar.** See [taskbar.md](taskbar.md).
- **CPU temperature.** Windows has no dependable official source; tools that
  show it usually install a kernel driver. That is the kind of risk Winoxide
  avoids, so it stays out until there is a clean way.
