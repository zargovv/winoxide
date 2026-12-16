# The floating taskbar (proposal)

A bar with round corners in the middle of the screen's lower edge, as wide as
what is on it. A background plugin: off until the user turns it on.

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

### Putting it back

1. The state found is written to a file **before** anything is changed.
2. Switching the plugin off, or quitting, puts it back.
3. If Winoxide crashes, the guard does (see plugins.md).
4. If both are gone: the next start, `winoxide.exe --restore`, or by hand in
   Settings > Personalization > Taskbar. With B also a restart of Explorer.

## The space beside it

A maximized window is a rectangle: it can't go around the bar. So either windows
get the whole height, or the strip is kept free and looks empty beside the bar.
Setting **When a window is maximized**:

- **Tuck away** (default). Windows get the whole height: 48 px more on each
  1080p screen. A window that reaches the bar makes it shrink to a thin handle;
  the pointer at the edge, or the Windows key, brings it back over the window.
- **Keep its space.** The strip is reserved the official way (`ABM_NEW`,
  `ABM_SETPOS`). What to do with the sides: the date and tray on the right, what
  is playing or copying on the left.
- **Stretch.** The bar grows to the full width and loses its corners while a
  window is maximized, and floats again after.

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
| Start, quick settings, notifications | Windows' own, opened by their shortcuts | where they appear: to try |
| Pins | our own list | Windows' can't be read officially |
| Progress and badges on buttons | - | **lost**: only Explorer is told |
| Other apps' jump lists | - | **lost**; our own menu instead |
| Windows+1..9 | - | keeps following Windows' own pins |
| Closing windows of admin apps | one admin prompt | as in Task Manager |

## Other programs' tray icons

The hardest part. There is no official list of them.

1. **A button that brings Windows' own bar out** for as long as it is used
   (first version). Nothing is imitated.
2. **Through the accessibility interface.** *Seen:* it gives the visible app
   icons with name and click while the taskbar is shown, and **nothing at all
   while it is hidden**. So it is of no use with B, except for reading the
   icons at a moment when the old bar is out anyway.
3. **A window that poses as the taskbar** to receive what programs send it, and
   passes it on. Complete, pictures and menus included; RetroBar does it. But it
   sits between every program and Windows. Against our rules; only as an
   explicit choice, if at all.
4. A DLL in Explorer (YASB, Seelen UI). No.

## Ideas

- **Explorer and Task Manager live in it.** Right click on the bar for Task
  Manager; right click on an app that doesn't answer to end it.
- **Copies in progress** as a small pill beside the bar.
- **Drop on it**: files held over an app bring it forward; dropped on Explorer's
  button they offer the pinned folders.
- **Each screen shows its own windows**, with the choice of all on each.
- **Scroll** over the volume, middle click for a new window.
- **Shutter's** roll of recent captures.
- Later: what is playing, unread counts for apps that offer them officially.

## To be aware of

- **The Insider build.** Microsoft is changing this very taskbar there (moving
  and shrinking it), so an update can break A or B. At each start the plugin
  checks that hiding worked, and if not puts everything back and says so.
- **Always on the screen.** It draws only when something changes, and nothing
  it asks of other programs may be waited for.
- **Three screens**: one window each; screens come and go, scales differ.
- **Keyboard and screen readers** have to reach it like the real one.
- **Glass.** Whether Windows can blur behind a round shape that changes size is
  to try; otherwise it is solid.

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
