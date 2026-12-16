# Winoxide

Responsive companions to Windows' own tools, built on lithe. They run beside
the stock ones and disable nothing: a Task Manager and an Explorer in one
program, `winoxide.exe`, which sits in the tray.

| Path | What |
| --- | --- |
| `crates/tasks-core` | Task Manager's model: snapshots, grouping, rates, startup entries, services, actions |
| `crates/tasks` | The Task Manager |
| `crates/files-core` | Explorer's model: folders, order, selection, and the helper process that drags, copies and opens |
| `crates/files` | The Explorer |
| `crates/winoxide` | The program: the tray icon, its menu, and the guard that restarts it after a crash |
| `crates/plugin` | How it runs an app: on a window thread of its own |
| `crates/look` | What they share on screen: colors, buttons, menus |
| `crates/icons` | Icons of programs and file types |
| `docs/decisions.md` | How they stay responsive and safe |
| `docs/plugins.md`, `docs/taskbar.md` | Where this is going |
| `docs/design-guidelines.md` | Identity and rules |

`sys/win` in each model talks to Windows.

```bash
./run-windows.sh explorer  # build and start on the Windows desktop, apart from a copy in use
./run-windows.sh tasks
./install-windows.sh       # into %LOCALAPPDATA%\Programs\Winoxide, and start it
./check.sh                 # formatting, lints for Linux and Windows, tests
```

**Task Manager keys:** arrows choose and unfold, `Delete` ends, `Ctrl+F`
searches, `Ctrl+1`…`4` change the page, the menu key or `Shift+F10` opens the
menu, `Esc` backs out.

**Explorer keys:** as in Windows: `Enter`, `F2`, `Delete`, `F5`, `Ctrl+C/X/V`,
`Ctrl+A`, `Ctrl+N`, `Ctrl+Shift+N`, `Ctrl+L`, `Alt+←/→/↑`. Typing jumps to a
name; `Ctrl+H` shows hidden files. Tabs: `Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`,
`Ctrl+1`…`9`, and `Ctrl+Shift+T` brings back the last one closed.

**Tray:** either click on the icon opens the menu. An app that is open comes
forward instead of starting twice. Beside it is what can be set from here, such as
Explorer's "Show hidden files". If an app stops responding, the menu says so and
offers to restart Winoxide. Quitting closes the apps' windows too. "Start
with Windows" is off until it is chosen.

**Command line:** `winoxide.exe` opens the menu at the pointer if it runs
already; `--open explorer [folder]` and `--open tasks` open an app, and a folder
alone opens the Explorer there.

For checks: `TASKS_DEMO` / `FILES_DEMO` run scripted steps and `TASKS_TRACE` /
`FILES_TRACE` print frame times. `tasks-core`'s example `probe` prints what the
sampler sees. `files-core`'s example `stuck` is a drop target that hangs;
`FILES_REHEARSE_DRAG` drags onto it without a mouse. `WINOXIDE_STATE` names another
folder for what is remembered. `WINOXIDE_APART=<name>` makes a run of its own beside the
one in use.
