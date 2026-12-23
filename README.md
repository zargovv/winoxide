# Winoxide

Responsive companions to Windows' own tools, built on lithe. They run beside
the stock ones and disable nothing: a Task Manager, an Explorer, a Viewer and an Editor in one
program, `winoxide.exe`, which sits in the tray. Screenshots and a floating
taskbar can be switched on in its menu.

| Path | What |
| --- | --- |
| `crates/tasks-core` | Task Manager's model: snapshots, grouping, rates, startup entries, services, actions |
| `crates/tasks` | The Task Manager |
| `crates/files-core` | Explorer's model: folders, order, selection, views, and the processes that drag, copy and open, and that look at files |
| `crates/files` | The Explorer |
| `crates/photos` | What reads photos, for the Viewer and the Editor |
| `crates/viewer-core` | What reads photos and videos, in a process of its own |
| `crates/viewer` | The Viewer |
| `crates/editor-core` | The Editor's timeline, loudness and mixing, and what reads and writes media, in a process of its own |
| `crates/editor` | The Editor |
| `crates/winoxide` | The program: the tray icon, its menu, and the guard that restarts it after a crash |
| `crates/plugin` | How it runs an app: on a window thread of its own |
| `crates/shutter`, `crates/shutter-core` | Screenshots, and the frame and the bar of a recording |
| `crates/recorder` | What records the screen, in a process of its own |
| `crates/words` | Text read out of a picture, by Windows |
| `crates/taskbar` | The floating taskbar, and Windows' own put aside while it runs |
| `crates/cursor` | The cursor kept on one screen |
| `crates/picker` | Colors picked from the screen |
| `crates/screen` | The screens frozen, and windows laid over them: for Shutter and the picker |
| `crates/keys` | Shortcuts from anywhere: which can be had, and who has which |
| `crates/look` | What they share on screen: colors, buttons, menus |
| `crates/icons` | Icons of programs and file types |
| `docs/decisions.md` | How they stay responsive and safe |
| `docs/cursor.md` | How the cursor is kept |
| `docs/picker.md` | The color picker |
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
searches, `Ctrl+1`…`4` change the page, `Ctrl+N` runs something (a program, a file, an address, also
as administrator), the menu key or `Shift+F10` opens the
menu, `Esc` backs out. A file or folder dropped on it, or its path in the search, shows who has it
open, which is why it can't be deleted.

**Explorer keys:** as in Windows: `Enter`, `F2`, `Delete`, `F5`, `Ctrl+C/X/V`,
`Shift+Delete` (deletes for good, after asking),
`Ctrl+A`, `Alt+Enter` (properties), `Ctrl+N`, `Ctrl+Shift+N`, `Ctrl+Alt+N` (an empty file), `Ctrl+L`, `Alt+←/→/↑`. Typing jumps to a
name; `Ctrl+H` shows hidden files. Tabs: `Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`,
`Ctrl+1`…`9`, and `Ctrl+Shift+T` brings back the last one closed. `Ctrl+Z` takes back the last move, copy,
rename, delete or new folder, and `Ctrl+Y` does it again. `Ctrl+F` searches here and in the folders within, `*` and
`?` stand for anything. `F2` with several files chosen renames them all in one line: what is found becomes what is
typed, and `#` counts. `Home` and `End` go to the first and the last. Back in a
folder, by Back or Up, what was selected there is again, as far down as it was.
Views: `Ctrl+Shift+1`…`3` or `Ctrl`+wheel for details, a grid and large pictures.
A folder keeps the one chosen for it, and those below it have it too; the same goes for
"Group by" (date, type, size) in the folder's menu. Tabs are dragged to move them, onto another
Explorer window's bar to move them there (the window it was the last tab of closes), and off the bar
into a window of their own. A folder keeps the order it was sorted in, for itself only.
A click on the tab that is shown scrolls to the top. Closed and opened again, also with
Winoxide itself, it has the same tabs, as far down, in the same place.
A click on the path (or `Ctrl+L`, `F4`) types one. Instead of a whole path a place can be named:
`downloads`, `appdata`, `temp`, `program files`, a folder of the one shown, or any variable that
holds a folder, followed by more of the path if wanted (`appdata\Microsoft`). What a name means is
listed under the field as it is typed: `↑`/`↓` choose, `Tab` writes it out, `Enter` goes. `%APPDATA%`,
`$env:APPDATA`, `$APPDATA` and `~` work too.

**Viewer** shows photos and videos. Explorer opens them in it, which can be switched off under
Explorer in the menu; Windows' default apps stay as they are. It reads what Windows has codecs for, the graphics
card does the work where it can, and deleting puts a file into the Recycle Bin.
The wheel zooms where the pointer is, `Shift`+wheel (or a sideways swipe) goes through the folder, and over
the sound the wheel changes the volume. A picture larger than the window is moved by dragging it. A double
click fills the screen. A right click opens a menu: copy the picture or the file, save a video's frame beside
it, open with another program, show in Explorer. A video with more than one track of sound (a game
and a voice, two languages) lists them under "Sound" in the menu: one or several at once, mixed as it
plays; `A` goes to the next one alone.
Keys: `←`/`→` go through the folder (in a video they skip, `Page Up`/`Page Down` always go through), `Space`
plays and pauses, `↑`/`↓` change the volume, `M` mutes, `L` repeats, `+`/`-` zoom, `0` sees
all of it or its own size, `R` rotates (the file stays as it is), `Ctrl+C` copies the picture or the video's frame, `Ctrl+S` saves the
frame, `Ctrl+Shift+C` copies the path, `O` opens with another program, `E` shows it in Explorer, `F` or `Enter` fills the
screen, `F5` reads it again, `Delete` deletes, `Esc` leaves.

**Editor** cuts and joins videos and sound on a timeline. Files come from Explorer's "Edit", the Viewer's
menu, a drop on the window or `Ctrl+O`, which opens our Explorer to choose them (as saving and exporting
do); a file added while it is open goes after the rest. Photos can be added too, and titles (`T`), which last as long
as they are pulled. The chosen picture has handles on the stage: dragged it moves, a corner makes it larger, a side
cuts it, and its menu places it (all of it, filling the frame, in a corner). The project's menu gives the frame
another shape, such as 9:16. Pictures are on tracks above, sound below, and a
video's picture and sound move together until they are unlinked. Each track of sound of a file (a game
and a voice recorded apart) gets a track of its own. A clip is
moved by dragging it, also onto another track (past the last one makes a new one), and trimmed by its
edges; both snap to other clips and to the playhead (`N` or the snap button turns that off, and `Shift` while
dragging). The wheel scrolls the tracks, `Alt`+wheel zooms about the pointer, `Shift`+wheel goes along,
`\` fits it all. The head of a track hides or mutes it. A right
click on a clip sets its volume and fades, brings it to the usual loudness (−14 LUFS, measured, short of
clipping) or unlinks it. Export writes MP4 (H.264 or HEVC), M4A, MP3 or WAV with Windows' own encoders, on the
graphics card where it has them: as large as the video or smaller, under a size if asked (8 MB for a chat,
say), the whole mix brought to the usual loudness if asked, and the tracks of sound mixed into one or,
in MP4 and M4A, kept apart. The project is saved as a `.wxedit` file (plain text, `Ctrl+S`), and opened
again by `Ctrl+O`, a double click in Explorer, or its name at the top, which also has "Save as" and "New
project"; a dot beside the name says it changed since. Files moved together with it are found again. Closing it
or quitting asks first, and after a crash what wasn't saved is there again.
Nothing is bundled: what Windows has codecs
for can be read.
Keys: `Space` plays, `S` splits at the playhead (the chosen clips there, or all), `Delete` deletes what is
chosen and `Shift+Delete` closes the gap too, `L` sets the usual loudness, `←`/`→` move a frame (`Shift` a second),
`Home`/`End`, `+`/`-` zoom, `Ctrl+Z`/`Ctrl+Y` undo and redo, `Ctrl+A` chooses all, `Ctrl+E` exports,
`Ctrl+S` saves (`Ctrl+Shift+S` elsewhere), `Ctrl+N` starts another project.

**Tray:** either click on the icon opens the menu. An app that is open comes
forward instead of starting twice. Beside it is what can be set from here, such as
Explorer's "Show hidden files". If an app stops responding, the menu says so and
offers to restart Winoxide. "About" says which version it is and leads to the settings' folder, where
`crashes.txt` notes what went wrong, if anything did; nothing is sent. Quitting closes the apps' windows too. "Start
with Windows" is off until it is chosen.

**Shutter** takes pictures of the screen: `Print Screen` frames something,
`Ctrl+Print Screen` takes the screen, `Shift+Print Screen` the same area again.
`Ctrl+Shift+Print Screen` frames something to record: a video (MP4) with the computer's sound and, if
wanted, the microphone; the same keys or the small bar beside it stop it. "Copy the text" (`Ctrl+T`) takes
the text out of what is framed.
It is off until its row in the menu is ticked; what it does, its recent
pictures and its settings are beside that row. If you have the older Shutter,
quit it first.

**Taskbar** (first version) floats at the lower edge of each screen, as wide as
what is on it. It is off until its row in the menu is ticked. While it is on,
Windows' own is hidden; that comes back as it was when you switch it off, quit,
or after a crash. A click brings a window forward or minimizes it, a right click has the
rest and what the app itself offers, such as a new private window, a middle click opens one more, and dragging puts it elsewhere; scroll over
the volume to change it, or click it for what plays and the volume of each program. The arrow opens the other programs' tray icons: drag
them onto the bar to keep them in sight, or back. "Each screen shows apps" in its settings
chooses between a screen's own windows and all of them. "Tray icons" there
leaves them to Windows' own bar instead. If Windows' bar is ever missing:
`winoxide.exe --restore`. What plays is
shown in the left corner with its controls, and above its app's icon; more apps than
fit scroll. An app's progress and its badge are on its icon, and `Windows+1`…`9` open the apps on
the bar. With more than one keyboard layout, the one in use is shown (ENG); a
click has the others.

**Start** opens Winoxide's own menu: type to find an app, a page of Windows' settings or a file of yours, or pick a pinned one, and the power button
has the ways to leave. Pinned apps are dragged into order, and one dropped on another makes a folder. Windows' own is one click away in it, or opens instead (Taskbar, "A click on
Start opens"). The Windows key opens it too, which can be switched
off; over a full-screen app, a game too, the bar comes out with it. Over an administrator's program
it opens Windows', as Windows doesn't tell us of the key there.

The network, the sound, the battery and the clock each open a panel: what is connected, with
switches for Wi-Fi and Bluetooth and the paired devices, how loud each program is, the power mode, and the notifications
beside a calendar. Where several things play, the wheel goes through them. They
can also be one panel (Taskbar, "A click on the tray opens").

**Cursor** keeps the cursor on the screen it is on: `Ctrl+Alt+Home`, and again to
let it go. It has a button at the edge of the menu, beside the Task Manager's. While the cursor is kept, Start has a
small lock on it.

**Color picker** (`` Alt+` ``, or its button beside Cursor's) shows the pixels under the pointer up close, with the color's
name and codes. The wheel zooms, a click copies, and a right-click opens all formats: how each is
written, which are shown, and which one a click copies. The screen is frozen meanwhile, so menus and videos
can be picked from.

**Alt+Tab** shows the open windows live, the last used first. Tab, the arrows or the mouse choose, Esc
leaves it, Delete closes a window. A game that has the screen to itself (exclusive full screen) is taken out
of that first, as nothing can be shown over it; Esc goes back to it. It can be switched off under Taskbar; then,
or over an administrator's program, it is Windows' own.

**Shortcuts** in the menu has all of them in one window, each to be changed there.

`Ctrl+Shift+Esc` opens our Task Manager. Under Shortcuts it can be another, or none (click it,
then `Backspace`): then it opens Windows' again, as it does when Winoxide isn't running, over an
administrator's program, and when ours doesn't answer. Windows' is always under `Ctrl+Alt+Del` too.

**Command line:** `winoxide.exe` opens the menu at the pointer if it runs
already; `--open explorer [folder]`, `--open viewer [file]`, `--open editor [file]` and `--open tasks` open an app, and a folder
alone opens the Explorer there.

For checks: `TASKS_DEMO` / `FILES_DEMO` run scripted steps and `TASKS_TRACE` /
`FILES_TRACE` print frame times. `tasks-core`'s example `probe` prints what the
sampler sees. `files-core`'s example `stuck` is a drop target that hangs;
`FILES_REHEARSE_DRAG` drags onto it without a mouse. `SHUTTER_DEMO` scripts Shutter
(its own pictures folder, the clipboard left alone), `TASKBAR_DEMO` the taskbar, `VIEWER_DEMO` the Viewer (`VIEWER_TRACE` says how long files took), `EDITOR_DEMO` the Editor
(`EDITOR_DRY=1` plays without the speakers);
`PICKER_DEMO` the color picker, on a screen of its own making;
`CURSOR_DRY=1` has Cursor only say
what it would do, and `CURSOR_DEMO` scripts its window. `WINOXIDE_TASKBAR=leave` keeps Windows' own where it is. `WINOXIDE_STATE` names another
folder for what is remembered. `WINOXIDE_APART=<name>` makes a run of its own beside the
one in use.
