# Design guidelines

Follows the house design language; this file adds what is Winoxide's own.

## Both

- **Menus** follow Windows 11's: icon actions in a strip nearest the pointer,
  groups, shortcuts on the right. They open right and down from the pointer
  and turn only at the window's edge. Every opening is a menu of its own: a
  second one grows where it was asked for while the first folds where it was.
  Their rows arrive in a cascade, every time; rows that answer late have one
  of their own.
- **A sub-menu is its row, drawn out** (lithe's `DrawnOut`, guide §4). Menu
  and panel are one piece with one outline and one shadow, joined at the row;
  nothing is put between them. The row's words go along 7 px, its light fades
  toward the join, and the other rows step back to 60 %. It
  opens from its row and folds into it, also where the window's edge moved it
  up; when the whole menu closes it folds while it goes along.
- **Rows cascade** when a page or folder arrives: 18 ms apart, the visible
  ones only, at most 14 steps. New data never replays it.
- **The chosen row** has a tint and an accent mark that slides to the next.
- **Folding uncovers.** The rows below slide away and the ones inside are
  revealed by them, at the same speed; nothing appears or goes at once.
- **Mica** behind the title bar and the sidebar, lighter under the page. Windows
  itself fades it to a gray when the window loses focus; our colors over it
  never change, as two fades at once show as rough frames. Menus are solid: blurring what is
  behind them would redraw that area for every frame they are open.
- `Hsla::opacity` multiplies the alpha a color has already. Pass the share
  (`t.row.opacity(hover)`), not `alpha * hover`, or the tint vanishes.

## Task Manager

**What it is for:** see what is using the machine, and stop it.
Jobs, in order: find the heavy process, end it, see the trend, control what
starts with Windows, control services.

**Kept from Windows' Task Manager:** the left navigation and its names,
processes grouped as Apps / Background / Windows, the heat-tinted columns
with totals in their headers, resource cards beside a large graph, Segoe UI
and a blue accent.

**Personality:** calm, exact, immediate.

**Signature: heat.** Load is always the same scale of one blue, from nothing
to full. It tints the cells, the header totals and the four-cell mark in the
title bar (CPU, memory, disk, GPU), which is the app icon come alive.

**Structure:** Processes, Performance, Startup apps, Services. One search
field, in the title bar, searching the current page.

**Rules**

- Rows never move under the pointer: while it is over the list the order is
  held (values stay live) and the header says so.
- Rows are keyed by process identity (id + start time), never position.
- A sentence beats a chart: the sidebar names what is busiest right now.
- Red is for ending things only.
- **There is one large graph**, and it is never replaced. Choosing another
  resource lets its curve flow into that one's, while the words around it swap
  toward the side the new card is on. "Each processor" parts it: the parts are
  pieces of the same picture, edge to edge, and each draws the curve together
  into its own as the gaps open, from the top left on. "Overall" is the way
  back, last out first in. Any of it can turn around half way.
- "Run new task" is a button that becomes its panel: one line, and whether as administrator.
- **Who has this open?** is answered by the list itself: a file dropped on the window goes into the search,
  and only the processes that have it open are left, looked for again as long as it is there.
- Everything has a menu: processes, the list and its heads, services, startup
  apps, resources. Copy and Look up are in every line's strip, at its end.
- Ending a Windows process asks once more, in the same button.
- Units are always shown. Disk traffic per process includes network and
  pipes as Windows counts it, so the column is called I/O, not Disk.

**Graphs run on evenly**, a second behind, instead of jumping with every
sample. A sample is a few pixels wide, so about 22 frames a second are enough;
that costs some 5 % of one core, and only while the page is shown. This is the
passing of time, not a reaction, so it is linear and not a spring. With
reduced motion they step.

**Deliberate exception:** figures step once per sample. A tool that measures
load must not draw at the screen's rate to show one new number. The same goes
for lines that a new sample reorders: they glide
only when the user moved them (sorting, unfolding), and lines whose figures
read the same never trade places. Gliding on every sample cost 22 % of a core.

Dark and light are separate palettes (`theme.rs`) and follow Windows.

## Explorer

**What it is for:** find a file, open it, put it somewhere else.
Jobs, in order: move through folders, find by name, open, move and copy
(dragging above all), rename and delete.

**Kept from Windows' Explorer:** places on the left, the path as clickable
parts, Name / Date modified / Type / Size, Windows' own file icons and its
words, its shortcuts, its dialogs for conflicts and progress.

**Signature: the path.** The address is where the user is and a row of drop
targets: every part of it opens and takes files.

**Structure:** tabs, each one folder. The search field filters this folder.
The sidebar holds the places the user pinned, then the drives. A pin is dragged
into its place: it lifts off, the others glide out of its way, and it lands with
the speed it was let go at. Escape puts it back.
The path shows as many folders as fit, from where we are up. Those above them
are behind a "…", which opens into a list of them, the nearest first; it never
leads somewhere by itself.

**Rules**

- A folder that answers late says which disk is being waited for, and Back
  works meanwhile.
- A drag always says in words what letting go will do ("Move to Music").
- Rows are keyed by name, never position. The selection survives a refresh.
- A drag from a name carries files. From anywhere else, beside a name too, it
  draws a box that selects; Ctrl flips what it covers, Shift adds it, Esc
  takes it back. A selected row carries from everywhere.
- Tabs share the bar down to 116 px, then it scrolls (wheel); the one shown
  is always in view, and `+` never leaves.
- Delete means the Recycle Bin. With Shift it is for good, and asks first.
- A click on the tab that is shown goes back to the top of its folder.
- Three views: details, a grid, and large pictures. The view belongs to the folder it was
  chosen in and to all below it, and so does grouping (by day, type or size: "Group by" in the
  folder's menu). Each group has a heading with its count; a click folds it.
- The order a folder is sorted in is its own, and remembered; others keep theirs. What is selected, or else the top row, stays in
  view when it changes, and tiles glide to their new places when they are sorted or
  the window's width changes.
- What was cut or copied wears a small badge (scissors or copy) in every window, and a cut
  picture is faded, as in Windows, until something else is put on the clipboard.
- A tab is dragged like a pin. Pulled well below the bar, it fades; let go there, it opens in
  a window of its own. Over another Explorer window's bar, the tabs there make room and it is shown
  there under the pointer, lifted; let go, it lands there with all it had, and that window comes forward.
- Typing a path, the parts fold into its text: each name glides to where it is written, each
  chevron straightens into a backslash, and the choice runs along under them. Leaving, all of it goes back
  the same way. Something else typed blurs out instead, and typing on shows the field at once.
  The field has an accent edge while it is typed in.
- Names come before syntax: a place is typed by its name, and what a name means is listed under the
  field with the folder it is, before going there. Variables are offered by the names people call
  them ("Local AppData"), with the variable beside it.
- The folder's name above the list is the folder: a right click on it opens the folder's menu.
- A folder opened while it is being renamed opens under its new name once that is done.
- What we don't do yet is one click away in Windows Explorer.
- All our apps show a file in this Explorer, selected: Task Manager's "Location",
  Shutter's pictures. A shortcut to a folder goes there in the same tab.

## Viewer

- **The picture is the window.** A name above, one line of controls below, no panels.
- Photos are never drawn larger than they are until zoomed; videos take the room there is.
- Going on, the next comes from the side it lies on and the one before fades: no black between them.
- Zoom holds what is under the pointer. While it moves it is a spring; in the hand it follows at once.
- It grows into full screen out of its window and goes back into it, and can be turned around on the way.
- The wheel zooms about the pointer; `Shift`+wheel, or a sideways swipe, goes on. Over the sound it makes it
  louder. The same for photos and videos.
- In full screen, what a key changes is said on the picture for a moment, above, where no controls are: the sound
  with its level, the time with how far was skipped (skips add up), how close it is, and notices.
- A click on the picture does nothing; two fill the screen.
- In full screen all else is black, the controls float and leave with the pointer once it rests.
- What can't be shown is said in words, with what can be done: again, with another app, in Explorer.
- Tracks of sound are ticks in one submenu, several at once; the choice is said on the picture.

## Editor

- **The timeline is the tool.** The picture above, one row of controls, the tracks below: no panels, no
  inspector. What is done to a clip is in its menu, by a right click, and in keys.
- Pictures are drawn above sound, the highest picture track first, as they cover each other. Picture clips
  show their frames, sound clips their wave, drawn by square roots so quiet sound is still seen.
- A clip in the hand shows where it will really go: blocked by another clip, it stops at it. Let go, it is
  there; undone or closed up, clips travel there, by springs in time, so zooming never makes them lag.
- One color for pictures (the accent), one for sound. The chosen clips have a light outline. A fade is a
  shade over its length; a gain is written beside the name.
- What a control does is said in the strip at the top while the pointer is on it, with its key.
- **A picture is placed where it is seen.** The chosen one has a thin outline and handles on the stage:
  dragged it moves, corners make it larger, sides cut it. It holds on to the frame's edges and middle, and a line
  says at which. What is under the pointer is taken, the highest first.
- A title is a clip like others. Its words, look and color are in one row under the stage, which is there only
  while a title is chosen, and never moves the picture while something is held.
- Export is the one primary button. Its menu keeps the choices (format, size, quality, a size limit, loudness)
  and stays open while they are changed; while it writes, the button fills with its progress and cancels.
- The window never waits: files are read and written by a process of its own, which can crash alone.
- Zoom and scroll glide; the time under the pointer stays under it while the zoom moves. Hiding or
  muting a track fades it, and its head's glyph turns into the other.
- The project's name is the head's first word, a button to its menu; an accent dot beside it says it
  changed since it was saved.
- Files are chosen in our Explorer, never in Windows' dialogs.
- What would be lost is asked about once, with Save as the primary answer.

## Choosing files (Explorer for another app)

- The window is an Explorer as ever, titled with what it is for. A bar under the list says it, with
  Cancel and one primary button: Open, Save, or Replace in red when a file would be written over.
- Files of kinds that can't be used are faint, as hidden ones are.

## Color picker

- **The pixel is never covered.** The card goes with the pointer, below it, and above where there is no room.
- One card for everything: it unfolds into the list of formats, and folds into what was copied.
- The pointer follows the hand at once; only the card's shape is on springs.
- What was copied is said in full, where the hand is, on the real screen.
- A hint says what the buttons do until the list was opened once.

## Properties

A small window of Explorer's own, for one file or many, a folder or a disk.

- What is changed is changed at once. There is no OK or Apply to press; if
  Windows refuses, it says why and shows what still is.
- It is there at once, with what Explorer knows already. The rest comes as it is
  found: what is in a folder is counted while one watches.
- One page, no tabs: what it is, its dates, its switches, then the details Windows
  has, under Windows' own headings. A click on a line copies it.
- Only what applies is shown. "From the internet" is there when Windows holds a
  file for that, with the button that lifts it.
- Security, sharing and earlier versions are Windows' matter: "More in Windows".

## Questions

Only for what can't be taken back; all else is simply done, and can be undone.

- It is in the window it is about, and that window waits. The title bar works on.
- The title says what happens to what. The yes is called what it does.
- Enter is the yes, as it was asked for on purpose; a key still held down from
  before is no answer. Esc, or a press beside it, is a no.
- The answer is about what was named, whatever is selected by then.

## Menus

A right click opens one, and the next on the same thing closes it. On another
thing it opens that one's instead.

Shared by all three.

- **One job, one row.** Other ways of what a row does (open: in a new tab, in a
  new window; move: up, down) are buttons at its end, not rows of their own.
  Pointed at, one finishes the row's sentence: "Open" stays, "in new tab" comes
  out of it. So no button needs a tooltip, and the row never looks like the
  strip, whose commands are different jobs.
- What is often done several times in a row (move) leaves the menu open.
- A tick is drawn by a pen, and taken back the same way.

## Tray menu

**What it is for:** open the Explorer or the Task Manager from anywhere.

**Signature:** the tray, with one tile on its way out.

**Structure:** one menu, the same as the apps' own, at the pointer. The apps come
first with their own icons, then what is set once, then Quit. No window, no
settings page. An app is added here only if it is one of ours. What is a lesser
way of the row above (a new Explorer window) is set in under it.

What a plugin can be told is in a panel beside its row. The row itself still does
the obvious: it opens an app, or turns on what runs in the background. A switch
changes at once and leaves the menu open. An app that is stuck says "Not
responding", and "Restart Winoxide" joins the menu at its far end, so that no row
moves under the pointer.

## Taskbar

**What it is for:** see what is open, get to it, and the time.

**Signature:** one piece that is as wide as what is on it. It parts into two
when the tray goes to the corner, and shrinks to a handle when a window needs
the space.

**Rules**

- Apps keep their place. Pins first, then the others in the order they came;
  a window coming forward moves nothing.
- The mark under an app says how much is open: a dot (only on another screen), a
  short line (one window), a longer one (several). In front or wanting
  attention, it is wide and in the accent.
- One window: a click brings it forward or puts it away. Several: it asks which.
- Pointing at it changes nothing on it: what there is to say is in the name above,
  after a moment. On the way to the next thing the name stays, goes along, and its
  words dissolve into the next ones.
- Buttons reach from one to the next and down to the screen's edge. What is seen of
  them is smaller.
- A menu or the tray's popup comes out from beside its icon. The icon stays
  where it is, lit for as long as it is open.
- An icon dips when its window is minimized and hops when it comes back. It steps toward
  the viewer when its window gets the focus, and the one before steps back: less than the
  other two.
- What is carried is never far from where it can be put: beyond that it resists.
- What not everybody uses has no place on the bar. It is a button in Start's menu.
- The bar changes its shape in steps that have a reason: down to the edge, then
  along it. What the user aims at stays where it is, as far as it can.
- What can be moved is dragged: apps among their kind, tray icons between the bar
  and their popup. The others make room at once.
- It steps aside by itself only when a window lies over it, and altogether only
  for full screen.
