# Winoxide

Responsive companions to Windows' own tools, built on lithe. They run beside
the stock ones and disable nothing: a Task Manager, an Explorer, and a launcher
in the tray that starts them.

| Path | What |
| --- | --- |
| `crates/tasks-core` | Task Manager's model: snapshots, grouping, rates, startup entries, services, actions |
| `crates/tasks` | The Task Manager |
| `crates/files-core` | Explorer's model: folders, order, selection, and the helper process that drags, copies and opens |
| `crates/files` | The Explorer |
| `crates/launcher` | The tray icon and its menu |
| `crates/look` | What they share on screen: colors, buttons, menus |
| `crates/icons` | Icons of programs and file types |
| `docs/decisions.md` | How they stay responsive and safe |
| `docs/design-guidelines.md` | Identity and rules |

`sys/win` in each model talks to Windows.

```bash
./run-windows.sh tasks   # build and start on the Windows desktop
./run-windows.sh files
./install-windows.sh     # all of it in %LOCALAPPDATA%\Programs\Winoxide, and start the launcher
./check.sh               # formatting, lints for Linux and Windows, tests
```

**Task Manager keys:** arrows choose and unfold, `Delete` ends, `Ctrl+F`
searches, `Ctrl+1`…`4` change the page, the menu key or `Shift+F10` opens the
menu, `Esc` backs out.

**Explorer keys:** as in Windows: `Enter`, `F2`, `Delete`, `F5`, `Ctrl+C/X/V`,
`Ctrl+A`, `Ctrl+N`, `Ctrl+Shift+N`, `Ctrl+L`, `Alt+←/→/↑`. Typing jumps to a
name; `Ctrl+H` shows hidden files. Tabs: `Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`,
`Ctrl+1`…`9`, and `Ctrl+Shift+T` brings back the last one closed.

**Launcher:** either click on its icon opens the menu. An app that is open comes
forward instead of starting twice. Starting the launcher again opens its menu at
the pointer. "Start with Windows" is off until it is chosen.

For checks: `TASKS_DEMO` / `FILES_DEMO` run scripted steps and `TASKS_TRACE` /
`FILES_TRACE` print frame times. `tasks-core`'s example `probe` prints what the
sampler sees. `files-core`'s example `stuck` is a drop target that hangs;
`FILES_REHEARSE_DRAG` drags onto it without a mouse. `FILES_STATE` names another
folder for the pins.
