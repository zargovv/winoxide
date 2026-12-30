# The floating taskbar

A bar with round corners in the middle of the screen's lower edge, as wide as
what is on it. A background plugin (`crates/taskbar`): off until the user turns
it on. The first version is built and ran once for 80 s on a real desktop (see
"The first version, tried"); what came after that only on a desktop that isn't
shown ("Since then"). What is missing is under "Not yet".

*Seen* = checked on Windows 26300.10248 or in other projects' source, December
2026. *To try* = expected, not tested.

## Stepping around Windows' taskbar

| Way | Touches | Verdict |
| --- | --- | --- |
| **A. Auto-hide, and our window over the edge that calls it** | one normal Windows setting | **not enough** on 26300 (see the trial) |
| **B. Auto-hide, and hiding its windows from outside** | the setting, and its windows until Explorer restarts | **works in the trial: the way to go** |
| C. A DLL inside Explorer that keeps it hidden | Explorer itself | no: breaks with updates, looks like malware |
| D. Winoxide as the Windows shell | a login setting | no: a failure leaves no desktop |

- Auto-hide is `SHAppBarMessage(ABM_SETSTATE)`. It is one setting for all
  monitors and survives a restart of Explorer.
- Auto-hide alone leaves a strip at the edge that brings the bar out, as does an
  app asking for attention. In A our own window lies over the strip, so the
  pointer never reaches it. The attention case is *to try*.
- B is what ManagedShell (RetroBar) does, looking 10 times a second whether the
  bar is back. We would be told by Windows instead (`SetWinEventHook`). *Seen:*
  Seelen UI found B not to be enough and went on to C, so some flashes of the old
  bar have to be expected.
- *Seen* in Seelen UI: setting the state again and again brings the bar back,
  and could crash Explorer on Windows 10 21H2. Set it only when it differs.
- `SHAppBarMessage` waits for Explorer: never on a window's thread.

### Games and other things that fill a screen

The bar goes while a window has a screen to itself (`sys/win/watch.rs`, `model::covers` and `spans`):

- it covers the screen to the last pixel, whatever the resolution is at the time;
- or it has no frame, reaches from edge to edge one way and leaves the same on both sides the other
  way: a game in 4:3 in the middle of a wide screen;
- or Direct3D says that the window in front has the screen (exclusive full screen), whatever size the
  window says it is.

A game that changes the resolution goes on arranging itself after that, so it is looked at again 1.5 s
later, and until then a game that had the screen keeps it. While no window is in front, the last one
counts, where it is then. A game's window counts even if it is of a kind that doesn't belong on a taskbar.

*Seen* with a test program on a screen of 1920x1080, switched to 1440x1080 in exclusive full screen: for
0.2 s during the change its window fit no screen, and after it had lost the screen no window was in front
for seconds. Both brought the bar back too early; what is said above about them came from it. Tried again,
the first was gone, and of the second 0.07 s were left.

The test program also lost its screen about 2 s after the change, both times. The bars were made anew 0.8 s
after any change of the screens, on top of everything. They now wait until no game has a screen in
exclusive full screen; mostly the resolution is the old one then, and they stay. With that (one run) the
program kept its screen for the 6 s until it gave it back, though another window had the keyboard by then.

### Putting it back

1. The state found is written to a file **before** anything is changed.
2. Switching the plugin off, or quitting, puts it back.
3. If Winoxide crashes, the guard does (see plugins.md).
4. If both are gone: the next start, `winoxide.exe --restore`, or by hand in
   Settings > Personalization > Taskbar. With B also a restart of Explorer.

How it is built (`sys/win/aside.rs`, the only file that touches Windows' bar):

- A thread of its own asks Explorer, and waits for it. The state found goes to
  `taskbar-was.txt` with the id of the process that changed it.
- It hides the bars 1.8 s after the setting was changed, looks whether they are
  gone, and tries twice more. Then it puts all back and says so.
- `SetWinEventHook` tells when a bar is shown, `TaskbarCreated` when Explorer is
  new: they are hidden again. More than 12 times in 10 s means that Windows
  wants its bar, and it gets it.
- Back it goes when switched off, at the end of `winoxide.exe`, when Windows
  ends the session, by the guard (only what its own process changed), and at
  the next start. `--restore` does it by hand: the file is gone then, which the
  running bar takes as the user's word and switches itself off.

## The space beside it

A maximized window is a rectangle: it can't go around the bar. So either windows
get the whole height, or the strip is kept free and looks empty beside the bar.
Setting **When a window needs the space**:

- **Tuck away** (default). Windows get the whole height: 48 px more on each
  1080p screen. Any window that reaches the bar makes it shrink to a thin handle,
  maximized or not;
  the pointer at the edge, or the Windows key, brings it back over the window.
- **Keep its space.** The strip is reserved the official way (`ABM_NEW`,
  `ABM_SETPOS`). What to do with the sides: the date and tray on the right, what
  is playing or copying on the left.
- **Stretch.** While a window is maximized, the bar settles: down onto the
  screen's edge, and from there its ground flows out along it. It keeps its
  corners; they go off the screen. What is on a parted bar doesn't move at all;
  in one piece, the apps and the tray go to where they are when it is parted.
  It is slow and doesn't swing past the sides: nothing on the screen is wider.

The reserved space never changes while the bar moves: every change makes
Windows resize all maximized windows. For games and full-screen video the bar
goes away entirely (`ABN_FULLSCREENAPP`), handle included.

## Parts

**Separation**: *Together* (one bar, a wider gap before the tray) or *Apart*
(apps in the middle, tray and date in the right corner). One shape that splits
like a drop and flows back, on springs.

| Part | How | State |
| --- | --- | --- |
| Open windows, switching, closing | window list and events | documented |
| Live previews | DWM thumbnails | documented |
| An app wants attention | shell hook messages | documented |
| Volume, network, battery, clock | their own interfaces | documented |
| Programs' own volume | Windows' audio sessions | documented |
| Choosing what plays the sound | Windows' own page, by its shortcut | no official way to do it ourselves |
| Start, all quick settings, notifications | Windows' own, opened by their shortcuts | where they appear: to try |
| Pins | our own list | Windows' can't be read officially |
| Progress and badges on buttons | what programs send the taskbar, beside their tray icons | not documented; without it, nothing is shown |
| Other apps' jump lists | - | **lost**; our own menu instead |
| Windows+1..9 | the hook that has the Windows key | ours, or switched off: Windows' own pins |
| Closing windows of admin apps | one admin prompt | as in Task Manager |

**Each screen shows apps**: *Open on that screen* (default; a pin with windows
elsewhere has a dot) or *Open on any screen*: every bar has all windows.

## Other programs' tray icons

The hardest part. There is no official list of them.

1. **A button that brings Windows' own bar out** for as long as it is used
   (first version). Nothing is imitated.
2. **Through the accessibility interface.** *Seen:* it gives the visible app
   icons with name and click while the taskbar is shown, and **nothing at all
   while it is hidden**. So it is of no use with B, except for reading the
   icons at a moment when the old bar is out anyway.
3. **A window in the taskbar's place** to receive what programs send it, and
   passes it on. Complete, pictures and menus included; RetroBar does it. But it
   sits between every program and Windows. **Built**, as the user asked for a
   popup of our own, and a setting: "Tray icons: In this taskbar / In Windows'
   own taskbar", which is way 1.
4. A DLL in Explorer (YASB, Seelen UI). No.

How way 3 is built (`sys/win/tray.rs`, and `notice.rs` for what is sent):

- The window is there only while the bar is on and Windows' own is aside. A
  thread of its own serves it and does nothing else, as programs wait for it.
- Everything goes on to Explorer, which gets a second at most and is given up
  on at once if it hangs. Its tray stays complete and it shows the
  notifications. If ours is gone, also by a crash, programs find Explorer's.
- It has to be the first of its class. That is looked at when windows change,
  not on a timer.
- When it comes, programs are told that there is a new taskbar, as Explorer
  does: they add their icons again. A program that doesn't listen to that is
  missing then, so Windows' own list of icons is looked through as well (decision 140).
- An icon is remembered by its id, or else by its program and number, in
  `taskbar-tray.txt`: on the bar or in the popup, and in which order. New ones
  go to the popup.
- Windows doesn't let us tell a program that runs as administrator of a click.
  It says so; "Windows' taskbar for a moment" in the bar's menu has its icon.
- Winoxide's own icon is left out: it has a button.

## Not yet

The copies in progress. An app that is ended by its menu is asked to close, nothing more.

## Ideas

- **Explorer and Task Manager live in it.** Right click on the bar for Task
  Manager; right click on an app that doesn't answer to end it.
- **Copies in progress** as a small pill beside the bar.
- **Drop on it**: files held over an app bring it forward; dropped on Explorer's
  button they offer the pinned folders.
- **Scroll** over the volume, middle click for a new window.
- **Shutter's** roll of recent captures.

## To be aware of

- **The Insider build.** Microsoft is changing this very taskbar there (moving
  and shrinking it), so an update can break A or B. At each start the plugin
  checks that hiding worked, and if not puts everything back and says so.
- **Always on the screen.** It draws only when something changes, and nothing
  it asks of other programs may be waited for.
- **Three screens**: one window each; screens come and go, scales differ.
- **Keyboard and screen readers** have to reach it like the real one.
- **Glass.** Windows' own covers whole windows, so the bar draws Mica itself: the
  wallpaper, blurred (`mica.rs`). It shows no windows behind the bar, as Mica
  never does. Each point has a share of the whole wallpaper's color: with a dark
  corner behind it, the separated tray was plain gray.

## The trial

Run on Windows 26300.10248 with three 1920x1080 screens: auto-hide switched on
by `ABM_SETSTATE` three times, for 24, 24 and 19 s.

| Question | Seen |
| --- | --- |
| Does Windows take the setting? | Yes. Maximized windows get the bar's 48 px within about 0.7 s, on all screens. |
| Does the old bar go away? | **No.** It stays where it was, drawn and on top, on both side screens in all runs, also without our windows over the edge. On the main screen another window was in front part of the time. |
| Why? | Not known. No button asked for attention and the pointer was elsewhere. Whether the switch in Settings does the same here wasn't tried. |
| Can our window cover the edge? | Yes, along the whole width, on all screens, without taking the focus. |
| Can the tray be read meanwhile? | Yes, in about 0.1 s; but the bar was visible. |
| Is it put back? | Yes: at the normal end, and by the guard after the trial was ended by force. The setting Windows stores was the same as before. |

Not tried: Start, quick settings and notifications, and touching the edge with
the pointer (both need the user's keyboard and mouse).

### B: auto-hide, and the bars hidden from outside

Two runs: one ended by force 4 s after hiding, one of 45 s.

| Question | Seen |
| --- | --- |
| Does the old bar go away? | **Yes**, on all three screens, and the space is free. |
| Does it come back? | Only at first: Explorer, still busy with auto-hide, showed it again for about 1.5 s (the trial hid it 1 s after asking). Then not once in about 45 s, with a window asking for attention and the focus moving 7 times. |
| Can the tray be read? | No: 0 elements, against 97 before. |
| Is it put back? | Yes, both times, the stored setting too. After the forced end the guard had it all back in about 3 s. |

For the plugin: hide only once Explorer has settled, and hide again when told
that a bar was shown.

Still open: Start, quick settings and notifications without the old bar; the
pointer at the edge; hours of use, sleep, screens coming and going, full-screen
games, and Explorer restarting. These come with the first version, used by hand.

## The first version, tried

One run of 80 s on the same three screens, used by hand, ended by its own quit.
A script noted which bars were visible and the class of the window in front.

| Question | Seen |
| --- | --- |
| Does the old bar go away? | Yes. Side screens after about 2 s, the main one a second later: Explorer brought it out once more. Then not again by itself. |
| The tray arrow? | Used three times. Windows' bar came out each time, **on all three screens**, though only the main one is asked for, and went again in about a second once it was left (once it stayed some seconds with another window in front; why isn't known). |
| Quick settings, Start, notifications? | Quick settings opened. So did one of Windows' own panels, three times; which one can't be told from its class. Where they appear wasn't noted. |
| Is it put back? | Yes, at the quit: all three bars, the state, and the setting Windows stores. |

Not tried for real: an end by force, `--restore`, full-screen games, sleep,
screens coming and going, hours of use.

## Since then

Checked on a desktop that isn't shown and has no Explorer, with a program that
shows seven icons the usual way:

| Question | Seen |
| --- | --- |
| Do icons come, change and go? | Yes, also again after the bar was switched off and on, and after Winoxide was ended by force. |
| Do clicks arrive? | Left, right, double, and the pointer over it, each at the right icon. |
| Does what is dragged stay? | On the bar and in the popup, and after a new start. |
| Does Winoxide's menu disturb the bar? | It isn't drawn once while the menu opens and closes. |

**The flicker** seen on a real desktop when Winoxide's menu opens did not show
there. For a moment no window is in front while the menu takes over, and the bar
took that for a change: the mark of the app in front went out, and the bar could
tuck away. It no longer does. Whether that was all of it is to be seen on a real
desktop.

**Menus under the bar.** Switched on from Winoxide's own menu, the bar was
placed after that menu and so over it, submenus included. A new bar goes under
what is open of ours now, and the menu comes on top again with each panel it
opens. A press on the bar raised it, too, as gpui activates any window that is
pressed; lithe's copy no longer does that to a window that isn't to be activated.

To try for real: closing menus by a press outside (a hidden desktop has no
mouse), passing icons on to Explorer, menus of programs opened from our
tray, programs that run as administrator, two densities at once.

**Icons swing with their windows.** One that is minimized pushes its icon down,
one that comes back pushes it up, some 5 px, also if it was done elsewhere than
on the bar. With several windows each does it. With reduced motion none does.

**The space wasn't kept free.** Programs, we too, reach the taskbar through the
first window of its class. While other programs' icons are shown on our bar, that
is ours, and it passes on what it gets. Explorer answered what came that way, but
kept no space: the bars were known to it, and the screens free to the edge. Now our
window steps behind Explorer's while we ask, and it is looked at afterwards
whether the space is free; if not, it is asked again, three times at most. With
the same cause and cure: [winshell](https://github.com/dante-sparras/winshell/pull/97).

**The bar came and went without end** when tucked away. It was never told that
the pointer had left (lithe's gpui does now, see its `PATCHES.md`). Tucked, it
took the pointer to be there and came out, found nobody, and went back. Seen on
the hidden desktop: 303 changes in six seconds before, once out and back now.
It also asks where the pointer is before it comes out.

**It stayed over a window that was resized onto it.** Tucking never asked whether a
window is maximized, only whether it lies over the bar. But the pointer that pulls
a window's edge down is on the bar as well, and the bar took that for being wanted.
While the user moves or resizes a window (`EVENT_SYSTEM_MOVESIZESTART` and `END`)
the pointer doesn't count now, nor after it until the bar is down.

**A dragged tray icon jumped** 5 px aside and 4 px down between the popup and the
bar. It was held by its button's corner, and the button has another size in each.
It is held by its middle now: measured, it doesn't move against the pointer.

**Tucked, each piece has a handle**: the apps, the tray when it is apart, and the
widgets. Any of them calls all of the bar.

**On a screen with another one below it**, the pointer isn't stopped at the edge: it
passed the 6 px of a handle between two looks and was on the lower screen. There a
handle is called from 24 px above the edge, only over the handle itself and only where
a screen goes on below. A bar that was called waits 0.9 s instead of 0.45 s for a
pointer that slipped through. Who wants it there all the time: a right click on the
bar, "Keep its space free on this screen". It is remembered by where the screen is
among the others. The pointer is never held or moved for this.

**Shutter's pictures show the bar**, with its previews: it is part of the screen.
Shutter had hidden it with all of Winoxide's own menus and overlays. Its menus are in the
picture as well, Winoxide's on Start too, unless the picture is taken from that menu.

**Winoxide's menu hung** with the pointer on it, since lithe's gpui is told when the
pointer leaves. Where Windows didn't count the pointer as being on the new window, it
said "left" at once, and again each time it was asked to watch; such messages go
before painting, so nothing was drawn any more (seen: the thread at 80% of a core, the
window's region empty). It is asked again after 0.1 s now.

**Winoxide has no button of its own.** A right click on Start opens its menu, which
has "Windows' taskbar for a moment" under Taskbar. Start has a small mark while something is
going on that could be forgotten, such as a cursor kept on its screen.

## Previews

**Resting on an app shows** *its name* (default) or *its windows, live*: a card for
each, above the icon (`peek.rs`). A click brings a window forward, a middle click
or the card's button closes it. The panel stays while the pointer is on it. There is
one: on the next icon it goes there and takes that app's size, as the names do, and
what was on it gives way to what comes. Many windows shrink to fit the
screen, down to half; beyond that, a click on the icon has the list.

**The pictures** are DWM thumbnails (`DwmRegisterThumbnail`), documented. Windows
draws them, live, into a small window of ours over the card (`live.rs`); we never
get the pixels, so there is nothing to keep in a folder, and no need to: Windows has
the picture at once. It belongs to the bar's window, so it is always right above it,
lets the pointer through, and has round corners from Windows 11 on. It can't grow
with the panel, so it fades in while that opens. From icon to icon it goes along, on
whole pixels, and is cut off where the panel ends (`cut`). The sign of a
window is only drawn where Windows has no picture, not while one is coming. A hidden
desktop doesn't draw pictures, so this is to be seen on a real one, minimized
windows above all. Until then the name stays the default.

**What an app plays** is under its cards, with cover, title and buttons
(`strip.rs`); with "its name" it is a small panel instead of the name. It also works
for an app that plays without a window.

**A click on an app with several windows** shows the same cards, and they stay until a
click elsewhere, a second click, Escape, or the choice of a window. With "its name", or
too many windows for cards, the click has the list in words.

**The buttons apps have for their windows** (`ThumbBarAddButtons`: Discord's "Mute" and
"Deafen") are under the picture, with their names below them on hover. The app's side asks
the first `Shell_TrayWnd` for its property `TaskbandHWND` and sends that window messages of
its own (`0x44C` to add, `0x44D` to change, `0x44E` the pictures), with memory shared with
the process that has the window. **That isn't documented**; it was found by looking at what
arrives. `band.rs` is that window while our tray is in front of Explorer's:

- Everything is passed on to Explorer's own, so its taskbar stays complete.
- Nothing has to be put back. Apps look for a taskbar again once the window they knew is
  gone, and find Explorer's (tried).
- `buttons.rs` reads what is sent and believes none of it: what doesn't look right makes no
  buttons. Presses go back the documented way (`THBN_CLICKED`).
- An app that was talking to Explorer's bar before ours was there keeps to it: its buttons
  come once it starts again.
- A window that has sent nothing 2.5 s after it came is told once more that there is a taskbar:
  some apps aren't listening yet when Explorer says so.
- Where the media strip has the same "next" or "pause", the app's own is left out
  (`AppButton::is_in`, by the word in some languages; an unknown word stays).
- With "its name" instead of live pictures, they are on the app's panel in words.
- `TASKBAR_BUTTONS=<file>` writes down what arrives, without the words on it: for an app whose
  buttons are missing.
- With "Tray icons: In Windows' own taskbar" there is no window of ours, and no buttons.

## What plays

`sys/win/media.rs` listens to Windows' media sessions
(`GlobalSystemMediaTransportControlsSessionManager`, documented), as Windows' own
volume panel does: what plays, its cover, and which buttons work. It only wakes when
something changes, on a thread of its own, and waits 1.5 s at most for an answer.
Tried once on a real desktop: two sessions, both with cover and controls.

**A press** goes out on its own thread (`taskbar-media-asks`), not behind the covers being read. The
sign turns at once, before the app has answered, and back if nothing has come of it after 2.5 s
(`media::Guess`). How soon the sound follows is up to the app.

A session belongs to an app by the id of its windows, or by the name of its file
(`media::belongs`).

## Widgets

A container in the left corner (`widgets.rs`), with a ground and, tucked, a handle of
its own. Each widget says how wide it is, or that it isn't there, and draws itself;
coming, going and making way is the bar's. The apps stay in the middle of the screen
until they need the space.

The first shows **what plays**. It comes when something plays, stays with that while
it does, and goes five minutes after a pause. A click brings the app forward.
"Show what is playing" turns it off.

### The weather

"Show the weather" in the menu turns it on; until then nothing is asked of anybody. It stands at the
left (`sky.rs`): the sky and the temperature. A click opens the next hours, each second one, and seven
days, with a line for how cold and warm they get among each other. "Change", or a first click, leads to
a field for the place.

- **From Open-Meteo.com**, which needs no account and no key, is free for uses that aren't commercial,
  and asks to be named: the last line of the panel does that. `weather.rs` knows what is asked and what
  an answer means.
- **What is sent** is what is typed to find a place, and then only where the place is, to about a
  kilometer. Where the user is, is asked neither of Windows nor of the network address.
- **When**: every half hour, after a failure in 1, 3, 10 and then 30 minutes, and at once when the
  network comes back. It goes along with the clock's minute and has no timer of its own. What is older
  than 3 hours isn't shown anymore.
- **How** (`sys/win/web.rs`): Windows' own web client, with its proxy and certificates. Two traps: it
  can't unpack what Open-Meteo packs and says only `0x80072F8F`, so nothing packed is asked for; and it
  keeps answers on the disk unless told not to.
- Celsius or Fahrenheit is as the user's region has it, or chosen in the menu.

`TASKBAR_DEMO="5:weather 61 -12"` makes one up: the code of the sky, the degrees, and `0` for night.

## Many apps

The apps take half of the screen's width at most, less if the tray and the widgets
need it. Beyond that they scroll with the wheel, half an icon showing that there are
more. Start stays. The app that comes forward scrolls into view, and a drag scrolls
at the ends.

## The keyboard's layout

Shown only if there is more than one: the first letters of the language's own name
for itself, as Windows does it. Its name and that of the layout are in the tooltip, as
two layouts of one language look the same on the bar.

- Each window may have a layout of its own, so it is the front window's that counts. It
  is read on the watcher's thread and asks no window anything (`sys/win/typing.rs`).
- Windows tells of a change through the shell hook, but not of each. So with more
  than one layout, it is looked at twice a second.
- A click lists them. The one chosen is asked of the window that is typed in
  (`WM_INPUTLANGCHANGEREQUEST`), as Windows' own switch does. A program that runs as
  administrator can't be asked; Win+Space works there, and the notification says so.

## The sound

A click on the volume opens our own panel above it (`mixer.rs`); the wheel and the
middle click on the sign do what they did.

- **The volume of all**, with the same wheel and middle click, and what plays it.
- **What plays**, all of it, one under the other, also if the widget is switched off. A click on
  one brings its app forward. More than three scroll.
- **Each program** that plays sound or could at once: the same ones Windows' mixer has.
  They are in a fixed order, so nothing moves under the pointer, with Windows' own sounds
  last. A click on a picture silences that program. What plays with several sessions is
  one line. More than four scroll.
- **Sound settings** opens Windows' page.

How it is built (`sys/win/sound.rs`): one thread has the device and tells when its volume
changes. The programs are asked about (`IAudioSessionManager2`) 2.5 times a second, and only
while the panel is open.

**Another device is chosen in Windows' own list**, one click away (`Win+Ctrl+V`, or the
settings on older versions). Windows has no official way for programs to set it. Those
that do, such as EarTrumpet and SoundSwitch, use an interface that isn't documented
(`IPolicyConfig`) and has changed between versions.

## The other panels

The network, the battery and the clock open panels of their own, made like the sound's
(`panel.rs`). **A click on the tray opens**, in the menu, says which of them are one: each its
own, network with sound and battery as Windows has it, or all in one. They are columns side by
side, so none has to scroll away. Where the screen is too narrow for that, each opens alone.

- **Network** (`links.rs`): its name and whether there is internet, and tiles for what Windows'
  quick settings have. Those that are lit are switches; the rest lead to Windows.
- **Battery**: how full, how long it lasts if Windows can tell, and the power mode. Without a
  battery, the power mode is beside the network.
- **Clock** (`notes.rs`, `day.rs`): the notifications, and the day in words and its month, in the user's own language and with the
  day the week begins with there. The wheel turns the months, and the month's name leads back.

| What | How | Ours |
| --- | --- | --- |
| Wi-Fi, Bluetooth on and off | `Windows.Devices.Radios` | a switch; if Windows refuses, its page opens |
| What is paired over Bluetooth | `Windows.Devices.Enumeration` | the corner of the tile opens the list |
| Connecting what plays sound | `KSPROPSETID_BtAudio`, one-shot reconnect and disconnect | a click on it. Windows has no such way for other kinds: they connect by themselves, and a click leads to the settings |
| The network's name | `NetworkInformation` | yes. The list of Wi-Fi networks needs the location permission since 24H2, so it stays Windows' |
| Power mode | `PowerSetUserConfiguredACPowerMode`, and `DC` on battery | a switch, hidden where Windows has none |
| Airplane mode, night light, nearby sharing, accessibility | nothing official to switch them | a tile that opens its settings |
| Cast, project, live captions | their shortcuts | a tile that presses it |
| Everything else | Windows' quick settings | a line at the end (`Win+A`) |

How it is built (`sys/win/links.rs`): a thread that is there only while such a panel is open
looks every 2 seconds. It begins with what was known last time, so no tile comes late. What the user switched is shown at once and isn't taken back by an answer
from before it.

## Several things that play

With more than one source, the widget has a small pager at its right: a dot for each, a long one
for the one shown, fainter for what is paused. Each cover has its app's icon on it.

- **The wheel** over the widget goes to the next one, and the widget stays with it until it has
  been paused for a while. So it does with what is paused from the bar, to go on from there.
- **Resting on the dots** says what else there is.
- **A click on the dots** opens a panel with all of them, each with its own buttons.

A browser tells Windows of one thing at a time, so two tabs of the same one are one source.

## Notifications

Beside the calendar, app by app: the latest of each, and the rest on demand. They are those
Windows keeps, read with `UserNotificationListener`: what is taken away here is gone there.
Windows still shows them as they come; nothing is switched off, and nothing is stored by us.

- **New ones** put a dot by the time, and one on each until the panel was closed.
- **A click** opens the app, and takes the notification away. Windows tells no other program what
  else a click would do, so buttons and replies are in Windows' own list, one line away (`Win+N`).
- **A cross** takes away an app's, and **Clear all** all of them.
- If Windows doesn't let apps read them (Settings, Privacy), the panel says so and leads there.

How it is built (`sys/win/notes.rs`): Windows tells only packaged apps when one comes
(`NotificationChanged` fails with "Element not found"), and a look takes it 0.8 s, so asking all
the time is no way. The folder it keeps them in is the doorbell: when something in it changes,
Windows is asked; no file there is opened. Our own look rings as well, which is waited out. Without
a ring it is asked every 3 minutes, and every 3 seconds while the panel is open. If the folder
moves one day, only the dot comes later.

## Start

A panel of the bar like the others (`start.rs`), with a search and all apps on the left, and what
is pinned on the right. **A click on Start opens**, in the menu, chooses between it and Windows' own.

- **Typing** finds an app by the start of its name, of a word, by its initials (`vsc`), or by what
  is in it (`apps.rs`). The arrows go through the list, Enter opens, Escape closes.
  Below the apps are the pages of Windows' settings (`pages.rs`) and the user's own files and folders
  (`files_core::finder`), found by their names. A file's right click has "Open its folder".
- **Pinned** starts with what is on the bar. Windows tells nobody what is pinned in its own Start.
  They are dragged into order (`pinned.rs`); dropped on the middle of another, an app goes into
  that, and they are a folder. New ones grow in, and those that leave shrink.
- **Dragged in**: apps from the list on the left, and files and folders from any
  Explorer (`brought.rs`). Held over the Start button, files open Start. A place opens among the pins for
  them, and nothing is kept until they are let go of. Our Explorer's menu has "Pin to Start" too, for
  programs, shortcuts and folders (`plugin::shelf`).
- **Folders** open out of their cell. The name is changed by typing over it; apps are dragged around in
  it, and out of it. One app left is no folder any more. Also in the right-click menus: into
  another folder, out of it, take it apart. `start-pins.txt` has an app a line, as before; a folder is
  `> Name`, with its apps set in by a tab (`board.rs`).
- **The power button** turns into Lock, Sign out, Sleep, Hibernate, Restart and Shut down: two
  clicks, so none of them is a slip. Programs are asked first and may say no, as with Windows' own.
  Hibernate is there only while Windows has it switched on (`powercfg /hibernate on`), asked each
  time the button is pressed, off the window's thread.
- **A right click** has what the app offers itself, Open, Run as administrator, and pinning here and
  on the bar. On the Start button it still has Winoxide's menu.

The apps are those of `shell:AppsFolder`, asked for on another thread when Start opens, and not again
for 20 s. An icon is looked up when its row is first seen, by four threads that take the last
one wanted first (`queue.rs`): some icons take Windows seconds, and 290 at once kept the visible ones waiting.

The Windows key opens and closes it. While Windows' own Start or search is open, the key is left to
Windows, which closes that with it.

## Numbers

`Windows+1` to `9` press the apps on the bar, from the left, as a click would; with `Shift`, one more window
opens. Pressed again, the app's next window comes. In the menu: "Windows+1 to 9 open the apps on the bar".

## How far an app is

What an app tells the taskbar is on its icon: the mark below it fills as far as it is (amber when it
is paused, red when it failed, all of it lit faintly when nobody knows how far), and its badge is in the corner,
such as the number of messages (`told.rs`, `band.rs`). With several windows, what needs the user counts first.

## An app that calls

An app that wants attention has an amber dot at its icon and a short amber mark below. The focused
window has a lit ground and a long mark in the accent: the two share neither color nor shape.

## What apps offer themselves

"New private window" and the like are the rows an app has put on its own menu (a *jump list*,
`sys/win/jump.rs`). Windows lets each app write its list, and has no way to read another's. It is
in a file in `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations`, named by a checksum of the app's
id. So that file is read, and never written. It isn't documented: if it isn't as expected, the menu
just has no such rows. The files an app opened last come from Windows (`IApplicationDocumentLists`).

They are read when the menu is asked for, off the window's thread. The menu waits 150 ms at most, and
then opens without them rather than have rows move under the pointer.

## Alt+Tab

Our own switcher, as an option that is on (Taskbar, "Alt+Tab shows windows in Winoxide's switcher").
The windows are in the order they were used, minimized ones too, as live pictures in the middle of
the screen with the pointer.

- **Tab** and **Shift+Tab** go through them, the arrows go where they point, **Esc** leaves all as it
  was, **Delete** or a middle click closes one. Letting go of Alt, or a click, takes it.
- A short press only goes to the last window: the panel comes after 110 ms.
- **Nothing in Windows is set.** A keyboard hook (`tabkey.rs`) takes Tab while Alt is down; without it,
  Windows' own is there again. It also is while something fills the screen, over an administrator's
  program, and when our window hasn't answered a press for 2 s. Each time it opens is numbered, so the
  end of the one before never counts as the end of this one, and a new press may come while it still closes.
- **Nothing in it moves.** Each window has its place and size from the first frame, worked out from the
  screen and not from the panel as it grows, and keeps them until a window opens or closes.
- The app in front would open its menu when Alt comes up alone, and Alt+Shift would change the
  keyboard's layout: so each Tab we take is followed by a key no keyboard has.
- Alt that came up without our being told (the lock screen) is noticed within 0.3 s.

`switch.rs` has the keys, the order and the grid, and asks the system nothing. `switching.rs` is
one choice from its start to its end, `switcher.rs` the window. `TASKBAR_DEMO="5:alt next; 6:alt take"`
goes through it without the keys.

## What moves

- **Panels grow from the bar each time.** A spring that is new starts where it is going, and a
  closed panel's is forgotten: so they were just there, unless clicked again before they were gone.

- **An icon steps forward when its window gets the focus**, and the one that had it steps
  back, half as far (`model::focused`). Less than minimizing, which swings. A window that comes
  up from the bar only swings; two windows of one app are one icon and don't nod.
- **What is dragged stays near where it can be put**: an app over the apps, a tray icon
  over the bar's icons and the popup. Pulled further it resists, and is at most 22 px away.
  Before, it could be carried to the edge of the bar's window, which then showed.

## Planned

Wanted, in no fixed order. Nothing of it is built.

- **More widgets.**
- **Our own windows in place of Windows' popups.** Explorer's Properties is the
  first (`sheet.rs`), and `look::question` asks. Next could be "Open with", the
  progress of copying, and what to do about a name that is taken.
