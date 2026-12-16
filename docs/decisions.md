# Decisions

Winoxide: responsive companions to Windows' own tools, built on lithe.

1. **Companions, not replacements.** Nothing in Windows is disabled, patched
   or redirected. The stock tools stay one keystroke away. Opening ours by
   default is a later, opt-in, per-user setting that can be undone.
2. **The window's thread never waits.** No file, registry, service, process
   or cross-process window call runs on it. It receives finished data over a
   channel and sends actions to worker threads.
3. **Admin rights per action.** The app runs as the user. An action Windows
   refuses can be retried through one UAC prompt, in a short-lived copy of
   the app that performs that action and exits. No elevated background task.
4. **No hidden data gaps.** What a normal user can't see is left out or
   named, never shown as zero.

## Explorer: nothing that can hang runs in the window

The stock failure: dragging files onto an app that is slow to answer freezes
that app *and* Explorer. `DoDragDrop` is a modal loop on the thread that
calls it, and each `IDropTarget` call into the other process is synchronous,
so a stuck target holds the source's UI thread.

5. **A helper process per job.** Drags out, the clipboard, copying, moving,
   recycling, renaming and opening files run in a short-lived copy of our own
   program (`files --work`), told what to do over a pipe. One is kept warm so
   that a drag starts at once. A blocked COM call can't reliably be canceled
   from outside; a process can always be ended, and ours is never waited for.
6. **We can't fix the other app.** A target that hangs stays hung until it
   recovers. What we promise is that our window doesn't join it: it says which
   app it is waiting for and offers to give up.
7. **Files are handled by Windows' own engine** (`IFileOperation`): its
   conflict and progress dialogs, its Recycle Bin, its admin prompt. We never
   delete or overwrite files with code of our own. Its dialogs get no owner
   window: an owner in another process ties both input queues together.
   They are dark when the user's apps are: the helper asks for it with
   `SetPreferredAppMode`. It has no public name, but is the only way, and
   concerns our own process only. Without it just their title bar is dark.
8. **Drags never delete.** If a target claims it moved the files but left
   them, they stay: a duplicate is better than a loss.
   Letting go is final: if the target only recovers once the pointer is over
   another window, the drop is canceled rather than landing there.
9. **A thread per folder read.** A disk that sleeps or a share that is gone
   blocks only its own thread; the answer is dropped if the user moved on.
10. **No shell extensions in our window's process.** Icons come from the
    file type or the program's own resources. Menu entries of other programs
    (WinRAR, Git) are asked for by a helper, after our own menu is up, and
    join it at its far end. An extension that crashes or hangs costs its
    entries, never the window.
    - Each extension is loaded by itself and Windows' own are skipped: ours
      covers them, and the whole menu takes seconds. It is one click away
      ("Show more options"). Extensions the user blocked stay blocked.
    - What an extension was told about outlives it (`offers::About`). WinRAR
      keeps the selection without a reference and crashes without it.
11. **Drops in are accepted at once**: the list of paths is taken and the
    work starts afterwards.

12. **Only the tab in front works.** The others keep their place, selection
    and history, but read, watch and draw nothing until they are shown.
13. **Pins are ours.** The sidebar's places are a text file of our own
    (`%LOCALAPPDATA%\winoxide\places.txt`); Windows' Quick access is
    neither read nor changed.
    Whether hidden files are shown is remembered the same way
    (`explorer.txt`), for all windows: an open one takes it over when it is
    turned to. Windows' own setting for it stays as it is.

Acceptance test (`examples/stuck.rs`): a drop target that sleeps in
`DragOver` or `Drop`. Our window must keep drawing and opening folders.

Known gap: taking the list of paths when files are dragged *in* is done by
gpui on the window's thread, so a source that hangs at that moment could
still hold us.

## One program, a window thread per app

14. **Apps are built in, and each has a thread and a gpui application of its
    own** (`crates/plugin`). One that hangs holds up no other. Its
    application ends with its last window; the thread stays and waits.
    Nothing may be detached that runs as long as a window does: it is kept by
    the window's view, or it and its workers outlive it.
15. **Nobody waits for an app.** It is asked for a window over a channel. If
    its thread died, the next request starts it again.
16. **A guard restarts Winoxide after a crash** (`winoxide --guard`), as one
    app's crash ends them all. Only after a crash: not when it was quit or
    ended by the user, and not twice in a row within a minute.
17. **A window only while the menu is open**, as large as the menu can need and
    not the whole monitor. Closed, Winoxide is an icon and threads that wait:
    no timers, about 60 MB.
18. **One run.** A second start hands over what it was started for and ends.
19. **Start with Windows is the user's to turn on**: one value in their own
    `Run` key, `Winoxide`, gone when it is turned off. Turned off in Windows'
    Settings instead, the menu shows it as off. An entry that started the old
    launcher from this same folder is changed to start `winoxide.exe`.
20. **Each app has its own icon and taskbar button**, though they share a
    program. One that is pinned starts `winoxide.exe --open <app>`.
21. **What a plugin can be told is data** (`plugin::Control`), and Winoxide
    draws it. It is remembered off the windows' threads and the plugin told
    afterwards, so a menu never waits for an app.
22. **A stuck app is named, not ended.** A thread can't be ended by itself
    without harm to the others, so the menu offers to restart Winoxide. That is
    the user's choice, as it closes the other apps too. The new run waits for
    the old process to be gone (`--after <process>`).
