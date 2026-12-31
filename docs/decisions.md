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
23. **Shutter has no tray icon, start entry or quit of its own**: they are
    Winoxide's. It reads the settings of the Shutter that was a program of its
    own once, and keeps its own in `shutter.json`; the old file isn't changed.
    If the old program still runs, it says so, as both want the same keys.
24. **Off means off**: the keyboard hook is gone, and its windows with it.
25. **Nothing of another program is asked for on shared threads or on a
    window's.** Parts of windows (UI Automation) are found on a thread of their
    own, and titles are read without asking the window.
26. **Pictures show our apps but not our menus.** A popup of Winoxide's is taken
    off the screen for the moment of a capture.
27. **One menu.** A plugin has none of its own: it says what it offers
    (`Control`: with its keys, whether it can be done now, where a group
    starts), and Winoxide's menu shows it. What needs more than a row is a
    panel of the plugin's, at the pointer, in the shared look.
28. **Windows' taskbar is put aside, not turned off**: its own setting
    (auto-hide) and hidden windows, from outside, no code in Explorer. How it
    was is on disk before anything changes, and five ways lead back
    ([taskbar.md](taskbar.md)). If it won't stay away, we give up, not Windows.
29. **The bar never waits.** What windows there are comes from a thread of its
    own that Windows calls; nothing is looked up on a timer but the minute.
    Titles and programs are read without asking the window.
30. **The bar doesn't take the focus**, except while a menu of its own is open;
    then it goes back to the window that had it.
31. **Start, quick settings and notifications are opened by their shortcuts**,
    sent as keys: there is no other official way.
32. **Pins of the taskbar are ours** (`taskbar-pins.txt`), as Windows' can't be
    read officially. Windows' own stay as they are.
33. **Tray icons are received in front of Explorer, and passed on to it.** There
    is no official list of them, and the bar without them was not enough. A
    window of ours, of the class programs look for, takes each message and hands
    it to Explorer, whose own tray stays complete. So nothing has to be put
    back: ours gone, programs find Explorer's. It is a setting
    ([taskbar.md](taskbar.md)).
34. **The bar's Mica is our own**: Windows gives it to whole windows only. The
    wallpaper, blurred and brought to one brightness, so that words read on any
    of them. Without transparency effects it is a plain color.
35. **At rest the bar lies on whole pixels**, and its pictures are made in the
    size they are drawn in. Centered, it would lie between two half of the time.
36. **What a click on the bar opens comes out from beside its icon**, which
    stays where it is and lit: no menu grows out of something that isn't
    turning into it (lithe's `Emerge`). So do the tray's popup, Winoxide's menu
    on the bar, and the "…" of Explorer's path.
37. **Any press elsewhere closes a menu**, in all of Winoxide: on the desktop,
    another program, or the bar, which never takes the focus. While a menu is
    open, Windows gives us a copy of the mouse's input (raw input); no hook,
    nothing is held up, and no keys.
38. **The bar settles instead of being pulled wide.** Stretched as one
    rectangle it slid all its icons over the screen, and its corners went square
    on the way. Now it goes down to the edge and only its ground flows out.
39. **An icon shows what its window did**: down when it is minimized, up when it
    comes back. One push on a spring, so it can be turned around at any time.
40. **Hover is tested by use, in lithe**, not app by app: what people do with a
    pointer, each as a test in a window without a screen. All windows of
    Winoxide get their hover from there.
41. **A preview's picture fades while its panel opens.** Windows draws it, on whole
    pixels, so it can't grow along. From icon to icon it does go along with the
    panel: standing still while that leaves would be worse than a pixel's step.
42. **Controls of what plays come from Windows' media sessions**, not from the
    buttons programs add to the taskbar's previews: those go an undocumented way
    that can only be taken over as a whole ([taskbar.md](taskbar.md)).
43. **Too many apps scroll**, instead of drawing closer together: an icon keeps its
    size and its place to click. Start stays outside of it.
44. **A widget says itself whether it is there**; the bar only gives it a place.
45. **There is one preview panel, and it travels.** It had been one per app, the next
    growing as the last one shrank: two things moving for one wish.
46. **Deleting for good is asked by us**, in the window, and done by Windows' engine
    without asking again. Windows still says what is in the way. What is too large
    for the Recycle Bin is still asked about by Windows.
47. **The second right click on the same thing only closes its menu.** On the bar and
    in lists everything answers the right button, so there was hardly a spot left to
    get rid of a menu. On another thing it opens that one's menu: at first it only
    closed there too, and felt like a click that was lost.
48. **Properties: we read what is plain, a helper reads the rest.** Names, dates,
    sizes and switches are read and set on a thread of their own. A file's picture
    and its details come from other programs' code, so that runs in a helper, as
    all of it does. What is still in the cloud isn't fetched for it.
49. **Links are counted, not followed**, when a folder's size is added up: what is
    behind them is somewhere else, and may lead back.
50. **Another program is chosen in Windows' "Open with".** Windows refuses to let
    programs change what opens a kind of file ("go to Settings"), and getting around
    that is what we don't do. "Always" in its dialog changes it.
51. **Our apps lead to our apps.** Where we have our own of something, no app of ours
    opens Windows' one, except where the row says so ("Show in Windows Explorer").
    What opens in Windows still: what we don't have yet.
52. **The pointer isn't held at the edge** to reach a tucked bar with a screen below
    it. A wall there would be felt on every way down. A larger place to call it from
    costs a few pixels over the handles only.
53. **The cursor is kept by Windows' own means, and never by itself.** No hook on the
    mouse, nothing at the start, and a game's own hold on it is left alone
    ([cursor.md](cursor.md)).
54. **What is going on is seen.** A mode that can be forgotten, such as a cursor that
    doesn't leave its screen, has a mark on Start, and the menu there ends it. At first it had an icon of its own on
    the bar, which was one more thing there.
55. **Shortcuts are shared knowledge.** A plugin says which it has, and what another has
    is refused with its name, not taken silently. All of them are chosen in one window,
    also those of what is switched off, which it says.
56. **Tools are in Start's menu**, not on the bar: each is a button in the row at the menu's
    edge, and is there without being switched on. At first they had a menu of their own to
    be switched on in, which was one more place for one thing. The Task Manager is there
    too: it is opened, like them, for a moment. The next one, a color picker, joins them.
57. **The taskbar's menus are part of the screen** for pictures of it. What was opened to
    take the picture isn't.
58. **The focus has a motion of its own**, smaller than minimizing: toward the viewer, not
    up or down, as nothing goes anywhere.
59. **What can't be dropped somewhere can't be carried there.** It resists instead.
60. **The Explorer goes on where it was**: tabs, sorting, scrolling, the way back, and the
    window's place, as it was in the window used last. It is written a moment after each
    change, so a crash doesn't lose it. A second window starts afresh. What was asked for
    gets a tab beside the others.
61. **Nothing undocumented for choosing the sound's device.** It stays a click further away,
    in Windows' own list.
62. **Whether the panels are one is the user's choice**, from each alone to all together. Together
    they stand side by side: everything is seen at once, and nothing is behind a second page.
63. **A tile says whether it is a switch.** What Windows gives no official way to switch isn't
    shown as off, as we can't know: it has no state, and a chevron that leads to where it is.
64. **Who looks pays.** The connections are asked about only while their panel is open, by a
    thread that ends with it.
65. **The wheel turns what plays, a click shows all of it.** Scrolling a panel open was the other
    way. With two sources the next one is what is wanted most, and a panel that only a wheel opens
    is found by nobody; the dots say both that there is more and which way it goes.
66. **The doorbell is a hint, not a source.** Where Windows keeps notifications isn't documented,
    so nothing depends on it but how soon we ask: all that is shown comes from the official way.
67. **Notifications stay Windows'.** We show and take away, and don't put our own pop-ups in
    place of its, nor switch them off.
68. **Two ways to connect, by what Windows has.** Only what plays sound can be asked to connect
    over Bluetooth. The other devices are in the same list, and lead to the settings instead of
    having a switch that does nothing.
69. **An app's own rows are read from Windows' file.** There is no official way to another app's
    list, and without it a menu lacks what the user knows from Windows. It is only read, and
    anything unexpected in it means no rows.
70. **The menu waits a moment rather than change under the pointer.** Rows that come late would move
    what is about to be clicked.
71. **Start leaves the Windows key alone.** Taking it needs a hook on the whole keyboard. That is to be
    the user's choice, with the other keys, and not a side effect of a new menu.
72. **Leaving takes two clicks.** The power button becomes the choices in its own row: no window to
    confirm, and nothing that shuts down under a single click.
73. **The Windows key opens our Start**, as an option that is on (the user's choice; 71 is history).
    A keyboard hook (`winkey.rs`) sees the key pressed by itself and lets it come up after an
    unassigned one, so that Windows takes it for a shortcut. Shortcuts with the key are untouched,
    nothing is set in Windows, and if our own press can't be sent the key is Windows' again. The hook
    is only there while it is wanted, and steps back under a full-screen app.
74. **Apps' own taskbar buttons are received after all** (42 left them out). What made it acceptable:
    everything is passed on to Explorer, and apps find Explorer's bar by themselves once ours is gone.
    The messages aren't documented, so whatever looks different is no button rather than a guess.
75. **What is dismissed stays in the list until it has left.** The state drops it at once; the view
    keeps it (`notes.rs`, `Listed`), gives its room back and takes no clicks on it.
76. **Scrollbars in panels lie in the panel's margin** (`draw::beside`), not over the buttons at the end
    of a row.
77. **Ctrl+Shift+Esc opens our Task Manager**, and is a shortcut like the others: changed or left empty
    under Shortcuts. Windows holds it itself and refuses it to `RegisterHotKey`, so for this one there
    is a keyboard hook (`summon.rs`), on a thread of its own, that keeps nothing but this press. Any other
    shortcut chosen for it needs no hook. `taskmgr.exe` isn't redirected in the registry: that would
    outlive us, and take Windows' own away everywhere.
78. **A Task Manager that hangs gives the key back.** It is the key for when something is stuck, and
    that may be us. A press is owed an answer; 2.6 s without one, and the next press is Windows' until ours
    answers again. The hook's thread decides that alone, so it holds when all the rest hangs.
79. **Alt+Tab is ours as an option that is on**, like the Windows key (73): a hook on a thread of its own,
    nothing set in Windows, and Windows' own switcher in a full-screen app, over an administrator's
    program, and when ours doesn't answer. Windows' shortcut is never unregistered.
80. **The order of windows is our own list.** Windows' order puts what is minimized last, where
    the user wouldn't look for what they just used.
81. **A media button shows what was asked, not what is.** Apps take a moment to say that they
    paused, which looked like a press that was lost. It is taken back if nothing comes of it.
82. **An app's button gives way to ours for the same thing.** Told by its words, as nothing else tells what
    it does: a word we don't know means two buttons rather than one too few.
83. **Folders in Start are made by dropping an app on another**, without a command for an empty one. A
    folder with one app is that app again.
84. **An app that calls looks nothing like the focused one**: an amber dot, and no lit ground. Before, it was
    the same pill in the same color, and was taken for the window in front.
85. **The Windows key counts only buttons that are down.** `GetAsyncKeyState` also tells of any click
    since it was last asked, and a click between two presses passed for one held with the key: Windows' Start
    opened instead of ours. While Windows' own is open, the key is Windows'.
86. **Plugins share what is pinned through a small shelf** (`plugin::shelf`), not through each other:
    Explorer says what to pin, and the taskbar says what is. With no taskbar there is no such row.
87. **A view goes for a folder and all below it** (`files-core/views.rs`). One for all folders would
    turn Downloads into a wall of icons for the sake of the photos; one for each would have to be chosen in every
    album. What a folder would have from above anyway isn't written down.
88. **What files look like is asked in a process of its own** (`--look`, `looks.rs`): thumbnails
    come from whatever other programs have installed. Two at once, only for what is in view. One that
    takes over 8 s is ended and that file does without; with nothing to do, they end after 20 s. Pictures are
    kept in memory up to 96 MB, never on disk: Windows has its own cache. Files still in the cloud aren't
    fetched for it.
89. **Where entries are is told by one model** (`views::Layout`), for drawing, the box that selects,
    the arrow keys and scrolling alike. Details are a grid with one column.
90. **Photos and videos are read in a process of their own** (`--show`). Codecs are Windows' and other
    people's, and files come from anywhere: one that crashes or hangs leaves a message and "Try again", not
    a missing taskbar. It ends with the window, and sleeps while nothing moves.
91. **Windows' codecs, not our own.** Media Foundation's engine plays, with the graphics card and without,
    and keeps sound and picture together; WIC reads photos. Nothing to ship or keep safe, and
    what Windows can't read is said. FFmpeg would read more, and can come later behind the same pipe.
92. **Pictures stay on the graphics card.** The process draws into a shared texture and hands its window a
    handle, so a 4K video isn't copied through memory (measured: 6 % of one core to read it, about 14 % for
    the window). A photo is read as large as it is shown, and whole once it is zoomed into.
93. **The neighbors are read ahead.** The next photo is there in 1 ms instead of some 250.
94. **A video without a picture is an error.** For some formats Windows plays the sound or just the clock and
    says nothing; after 2 s of that we do.
95. **Explorer opens them in the Viewer, as an option that is on.** Nothing is registered with Windows: elsewhere
    the user's default apps open, as before.
96. **"In the Recycle Bin" is said once it is true.** The viewer goes on to the next file at once; one that
    couldn't be deleted is put back, with the reason.
97. **The switcher's windows have their places before the first frame** and keep them. They were worked out
    from the panel as it grew, which let one wrap to another row on the way.
98. **An end belongs to one opening of the switcher.** It was one flag for all, so pressing Alt+Tab again while it
    closed could be taken for a press nobody answered, and went to Windows.
99. **The color picker freezes the screens** instead of following a live one. A menu or a tooltip would
    close at the click, and a video would have moved on; and it needs neither a hook on the mouse nor a window
    that hides from recordings.
100. **A tool may draw, but only while it is used.** The picker's thread sleeps until the shortcut, starts
    gpui then, and gives it back a minute after the last color.
101. **Shutter and the picker share `crates/screen`**: taking the screens and laying windows over them was
    Shutter's. What it draws on them stayed there.
102. **Color names come from Oklab, hue before lightness.** In RGB a pale blue is nearest to a gray. Grays
    are named only by grays, or a page's background would be called after a flower.
103. **What is remembered is written in order.** Two quick clicks wrote the same file at once, and the first could
    win.
104. **An app looks and starts as Windows' list of apps says**, if its windows have an id of their own. One
    program may be several apps: a browser's private windows had the browser's icon, and "New window" on them
    opened a normal one. Only what isn't in the list goes by its program.
105. **In the Viewer, an input does the same for photos and videos.** The wheel goes through the folder, with
    `Ctrl` it zooms. The arrow keys are the exception, kept on purpose: in a video they skip and change the
    volume, as everywhere; `Page Up`/`Page Down` go on in both.
106. **A click on a video does nothing.** It paused, and then also when the window was only meant to be
    focused, dragged or filled by a double click. There is a button, and `Space`.
107. **A video that is looked at closely is read at its full size**, and for the window's size again after.
    Otherwise zooming would only enlarge what was already made smaller.
108. **The Viewer's helper process copies and saves pictures**, as large as they are: it has the codecs, and a
    large photo takes a while. If the window is closed meanwhile, it isn't ended but finishes first (20 s at most).
    The window that owns the clipboard goes at once, as others would wait for its answer when they copy something.
109. **A saved frame goes beside its video**, named for its time, as with Windows' Photos, and never over another
    file. Into Pictures only where nothing can be written there. A photo has no "Save": it is a file already.
110. **Groups are bands of the layout.** Each starts a row of its own under its heading, and the arrows go
    through them as they are seen. Without groups the list is one band, so there is one way to place, find
    and select rows.
111. **What was cut or copied stays marked until the clipboard changes.** Its sequence number tells, and is
    read without opening the clipboard, which another program may hold.
112. **A rename shows at once.** The row has its new name before Windows has done it, and opening it waits
    for the rename instead of going into a folder of the old name, which may be gone by then.
113. **The Alt+Tab pictures grow with the panel.** They are Windows' and placed by hand, so they get the
    panel's scale each frame and come with it, rather than waiting for it in their final places.
114. **A sort belongs to its folder alone.** It went with the tab into every folder; a view goes to the folders
    below, but sorting Downloads by date says nothing about what is in it.
115. **The taskbar's icons don't move while it is tucked away.** A nudge is speed given to a spring, and
    nothing spent it while the icons weren't drawn: all of them played at once when it came out. Now there
    is none while it is away, and what was left is put at rest when it comes back.
116. **The Windows key opens our Start over a full-screen window too**, a game's as well: the bar comes out
    with it there, over the window, and goes again with it, as Windows' own Start would. The key was left to
    Windows then, which opened its own. Alt+Tab is still Windows' in a game.
117. **Windows' bar is fought patiently.** At the start Explorer is given about 20 s to let go of it, asked again
    each time, as at logon it is still starting. Later, when it keeps bringing its bar back, it may have it for
    a few seconds before it is put aside again; only if that goes on for minutes does the taskbar stop, and it
    says which of the two it was. Only Explorer's bars count: one of our windows has their class.
118. **Alt+Tab is ours in a borderless game.** It was left to Windows over anything that filled a screen,
    and most games today are borderless windows. Now only Direct3D's exclusive full screen keeps Windows' own
    switcher, which knows how to take a game out of it (`SHQueryUserNotificationState`).
119. **The Viewer's wheel zooms**, about the pointer; `Shift`+wheel, which Windows makes sideways, and a
    sideways swipe go through the folder. A zoomed picture is moved by dragging. Leaving full screen, the
    window's own color covers it until Windows has put its backdrop back, a few frames later: what was
    behind the window showed through for a frame.
120. **A folder is come back to as it was left**: what was selected there and how far down, by Back, Forward,
    Up or a link, for the last 256 folders of a window. Up selected the folder come from, and still does
    where the parent wasn't seen before. A press in the list takes the keys back from the search field,
    which kept `Home`, `End`, `Delete` and typing after a click on a file.
121. **A group folds with motion.** The rows and headings below travel to their new places from where they
    were drawn, rows coming from below the window too; the group's own rows drift a few pixels toward its
    heading and fade, quickly, so that what moves up over their place never crosses them for long. A fold
    begun while another is on its way starts from where that one got to. Rows don't gather under the
    heading: a pile of them read as a smudge.
122. **The Editor reads and writes with Windows' codecs, in a process of its own.** Nothing is bundled
    (no FFmpeg): Media Foundation decodes and scales on the graphics card where it can, and its encoders
    write H.264, HEVC, AAC and MP3, on the card where there is one. What Windows can't read is said so, by
    name. A codec that crashes or hangs takes only that process; the next thing asked starts another, told
    the project again.
123. **The sound keeps the time.** Playing, the speakers' clock says where the playhead is and pictures
    follow it, so they never drift apart. Pictures for the window come at the size of its room, as video
    planes the graphics card draws, and only the newest asked for is made.
124. **The mix is the same everywhere.** Every file's sound is brought to 48 kHz and two channels by one
    resampler and mixed with its gain and fades by one mixer, for the speakers, the export and the
    loudness measure alike: what is heard is what is written.
125. **The usual loudness is measured, not guessed.** A file's loudness is measured once as it is added
    (EBU R128: K-weighted, gated, in tenths of a second), so a clip's is known at once, for any part of its
    file. It is brought to −14 LUFS, as streaming services play, but never past 1 dB under full scale at its
    peak. For the whole export the mix is measured first, then written.
126. **A size limit sets the bitrate.** "Under 25 MB" is turned into bits a second from the length, less
    the sound and a little for the container, rather than encoding twice: an encoder that keeps to its
    average lands near it, and under it with the margin.
127. **A tab moves between windows by being carried there.** While it is held, the window it is over
    is asked of Windows (the one seen in front at the pointer), and that Explorer window draws it in
    its bar, as all the windows live on one thread; nothing is sent between processes. Let go, the
    tab goes as it was, history, choice and place in the list, and isn't kept to be reopened where
    it came from. A window whose last tab left closes.
128. **The address takes names before variables.** `%APPDATA%` is how Windows writes it, not how
    people think of it: a place's name, a folder here, or a variable's name alone goes there, and is
    listed with the folder it means while it is typed. Every usual spelling of a variable still
    works. Which variables hold folders is asked of the disk off the window's thread.
129. **Each track of sound is a track.** A file's tracks of sound go on audio tracks of their own,
    linked to its picture, and a clip says which one it plays. Windows' reader lists an MP4's
    streams last first (seen with two and three tracks; MKV keeps the order), so for the MP4 family
    the list is turned around: the Editor, the Viewer and other players then agree, and an export
    with the tracks kept apart reads back in the same order.
130. **The Viewer mixes tracks by playing them side by side.** Windows' player hears one track of a
    file at a time, and doesn't say what it does with two. A track beside the first one chosen is
    played by an audio-only player of its own that follows the video: play, pause, seeking,
    repeat and volume go to both, and it is put back in step when it is more than 0.12 s off.
131. **A project is plain text.** One line for each file, track and clip, a version on the first
    line, lines not known passed over: it can be read by eye, and a later Winoxide can add to it.
    Missing files are looked for beside the project, as a folder moved as a whole has them.
132. **Our Explorer chooses files for our apps.** The app leaves a question (what for, which kinds,
    open or save) with Winoxide, and the next Explorer window takes it: the folders are browsed as
    ever, files of other kinds are faint, a bar says what for, and Open or Save answers and closes
    it. Closed any other way, nothing was chosen. Saving always writes the kind offered, a file
    picked only lends its name, and replacing one takes the red Replace button or a second Enter.
    Such a window is not remembered as the Explorer's last.
133. **The timeline's view glides.** Where the view goes is kept apart from what is shown, which
    follows on two springs: the time under the zoom's anchor, in pixels, and the scale, as a log
    ratio. Taking both to nothing zooms about the anchor without it moving, and a new change starts
    from what is shown, at its speed.
134. **The Viewer and the Editor have icons of their own on our taskbar.** Their windows were grouped
    under Winoxide's icon. Folding them into Explorer would make them harder to find and close
    apart; as apps of their own they keep their windows, names and icons. The Editor is offered in
    Start; the Viewer isn't, as it has nothing to show without a file.
135. **The Editor's pictures are BT.709 in video's range.** Windows' processor, asked only for a
    size, guessed the colors it gave (BT.709 video came out too light and off in hue), and a
    BT.601 or full-range file was labeled as BT.709 without being converted. So the processor
    is told the file's own colors and only scales, and a picture in another standard is turned
    into BT.709 video range as it is read (`colors.rs`): the window and the export see the
    same, and exports say BT.709, which players would not assume for a small one.
136. **Our own windows are asked again for their app.** gpui shows a window before it can be
    given its id and icon, and the taskbar's watcher kept the first answer: a window that
    never changed its title stayed Winoxide's. A window of our own process that has no id yet
    is asked again each time it is looked at, and the Editor's title carries the project's
    name.
137. **Exclusive full screen is left, not drawn over.** There Windows hands the screen to the game and
    composes nothing on it: only what is drawn from inside the game shows, as Steam's overlay does. That
    means loading code into other programs, which anti-cheats rightly take for cheating, so we don't. What
    works is what Windows' own Start relies on: a game that loses the keyboard lets go of the screen by
    itself. Start and the Task Manager take it as they open (all three were tried over a Direct3D 11
    program). Alt+Tab, left to Windows there until now (118), takes it with the first press, waits for the
    game to let go (measured: up to 1.6 s; 3 s at most), and gives it back if nothing is chosen. Whether a
    game has the screen is asked at the press: Windows tells of no change, and a game may take it long
    after its window came up. It says so of some borderless ones too, which then only lose the keyboard
    while the switcher is open. Most games run borderless now, also many that say "full screen", and there
    ours are simply over them.
138. **The path has one drawing on its way.** Folding into its text, the parts were faded against a
    moving copy, and that against the field: it dimmed at both ends, sank by two pixels and smeared as the
    two copies crossed. Now only the moving one is drawn (`into_text.rs`), from exactly where the parts are
    to exactly where the field writes, and the real one takes over when they differ by less than a fifth of
    a pixel. It is painted at fractions of a pixel, as the text is. Folders behind the "…" slide in
    from beyond the field's edge, and a text wider than the field goes to where the field has scrolled it.
139. **A window that came forward over a game is lifted once more.** A game lets go of the screen a moment
    after it lost the keyboard, and then lies over the very window that took it: our Task Manager had the
    keyboard and was not to be seen. So `come_forward` and the taskbar's `forward` look for up to 4 s
    until the game has let go, and lift the window over it, as long as it is still the one in front
    (lithe's `desktop::stay_over`).
140. **Tray icons that were there before us are looked for.** Programs are asked to add theirs again (33),
    but not all listen: Spotify and NVIDIA's helper were missing here, having started before Winoxide, and
    others answer only after a while. Windows keeps a list of every icon it has ever shown, for its
    settings (`NotifyIconSettings`: program, number, words, picture), and says of a given one whether it
    is there now. 3 s and 30 s after the start we show what is there and never reached us. Both are only
    read; if Windows changes the list, we are where we were. One its program keeps hidden is in the list
    only if it was ever shown. What isn't known is how such an icon is pressed: a left click brings up its
    program's window, and otherwise we say so. Each time the program changes the icon, it is told that we
    don't have it, until it has said how it is pressed: most add it anew then, with everything.
141. **File work can be taken back.** Windows' engine tells of every file what became of it, and that is
    remembered (`past.rs`; 50 deeds, for all windows together, as long as Winoxide runs). `Ctrl+Z` is one
    more job of the engine: back to where it was, out of the Recycle Bin, or a new copy into it. Nothing is
    ever erased by that, and what took another file's place stays and is told of, as the other one is gone.
142. **A search goes on in the folders within.** Names only, read from the disk by a thread as the search
    is typed: no index of ours, and Windows' is switched off on many computers. What is in the folder itself
    is there at once, the rest joins in a group of its own, each with the way to it; 2,000 at most.
143. **Several files are renamed at once** in one line at the bottom, not in a window: what is found
    becomes what is typed, `#` counts, and the list shows the new names meanwhile. Names that would clash or
    aren't allowed are said before anything is done, and names that trade places go by way of others.
144. **Start finds settings and files too.** The pages of Windows' settings have documented addresses, but no
    list: `pages.rs` is ours. Files are those in the user's own folders, by name, read when something is first
    looked for; hidden ones, `AppData` and folders that begin with a dot are left out: apps would be buried
    under what programs keep there.
145. **Progress and badges reach us with the icons.** Programs tell Explorer through the same window that
    their tray icons go to (33), which is ours while the bar is on: each is passed on as before, and shown.
    None of it is documented: a message that looks different one day is passed on and shows nothing.
146. **Windows+1 to 9 open the apps on our bar**, by the same hook as the Windows key (116), with the same
    rule: what Windows couldn't be kept from is not done twice. It can be switched off.
147. **A window where nothing happens costs nothing.** gpui asked every window to paint with every frame of
    the screen, for ever. Now it is asked when it has something to paint (lithe, `PATCHES.md`), and the
    taskbar at rest went from about 5 % of one core on three screens to nothing measurable.
148. **A recording is made in a process of its own** (`crates/recorder`), as drivers of graphics cards and
    of sound take part in it: one that crashes takes only that with it, and if Winoxide goes, what was
    recorded is still put into its file. Pictures come from Windows' own capture, which leaves out our bar
    and the line around the part, and stay on the graphics card up to the encoder. Where
    Windows insists on it (Windows 10, or Windows 11's privacy settings), a yellow line around the screen says
    that it is captured; we ask for none and leave it there if so.
    The file always has a track of sound, silent while none is wanted, so that sound can be switched on in
    the middle. The microphone is off until it is chosen.
149. **Text in pictures is read by Windows, on this computer.** Nothing is sent anywhere. It reads one
    language at a time and doesn't say how sure it is, so each of the user's is tried and what came out
    says which it was (`crates/words`).
150. **The Editor lays pictures over each other itself** (`compose.rs`), in the form encoders take, with
    the same lines for the preview and the file: what is seen is what is exported. A clip's place is kept as
    shares of the frame and its cut as shares of the picture, so a small preview, a large file and another
    shape of the frame agree. Titles are drawn by Windows' own text engine, once for each size, and are then
    pictures like others.
151. **What isn't saved isn't lost.** Closing the Editor or quitting Winoxide asks first; a window that
    doesn't answer in 2 s can't ask either and isn't waited for. A copy of an unsaved project is kept beside
    our settings and comes back after a crash or when Windows logs off, which isn't held up. Projects and
    exports are written beside their place and put there once they are whole.
152. **Who has a file open is asked of Windows' Restart Manager**, as installers do. It is documented, needs
    no rights and looks into no process. Task Manager only asks: nothing is closed by it. A folder stands
    for the first 1,000 files in it.
153. **Crashes are noted for the user, not sent.** `crashes.txt` beside the settings has when, which part
    and where in the code, 64 KB at most; "About" in the menu leads there.
154. **A helper is of the same version as its window.** Put over a copy that runs, a new version would be
    started as its helper and the two might not understand each other. So whoever starts one looks whether
    the file is still the one we were started from, and says that Winoxide has to be started again.
155. **A game in 4:3 has its screen too.** One was reported to keep the taskbar. Only a window that covers
    its screen counted, so a 4:3 picture in the middle of a wide one didn't; and moves of a window that
    doesn't belong on a taskbar weren't followed, so one that got its size after the resolution changed was
    missed. Now both count, and what Direct3D says is asked as well. And the bars
    aren't made anew while a game has the screen, which seems to have thrown it out ([taskbar.md](taskbar.md)).
156. **The weather is asked for a place the user typed.** Windows could tell where the PC is, but that takes
    a permission and says more than a widget needs; an address lookup would tell a third party. So it is off
    until it is turned on, and nothing is sent before there is a place. Open-Meteo needs no key that would
    have to be kept in the program.
157. **An export has a quality, High unless chosen.** One bitrate had to do for all, and H.264 was written in
    its Baseline profile, Windows' default. Now it is the High profile, which every player knows, and the choice
    is bits per pixel (`plan.rs`): 0.1, 0.25 or 0.5. Measured with a moving clip of 1080p at 60, as PSNR to what
    it was made of: 32.6 dB before, now 33.0, 35.9 and 39.1. Other settings of the encoders, such as two pictures
    made of later ones or a variable bitrate, made no difference worth it on the graphics card, and each is one
    more that some card may refuse. Windows' own encoder is told not to make pictures of later ones, as the
    file then begins a picture late. A size limit counts more than the quality. The menu says how large the
    file gets, about: a bitrate, unlike a constant quality, can be told before.
158. **What a file says about its times is read by us where Windows gets it wrong** (`times.rs`). An MP4 may say
    that a track begins later than its first piece, as nearly all with pictures out of order or with AAC do.
    Windows' reader passes over that: *seen* with a flash and a beep at one moment, the picture came 45 ms after
    the sound, and what was cut off without writing the file anew was there again. Of MKV and WebM it says half
    the rate, and leaves out every second picture once it converts them. That is only put right where the
    pictures, counted, really come twice as fast, so a Windows that says it right is left alone.
159. **A recording in fragments is as long as what is in it.** Recorders write such files as they survive being
    cut off. Windows plays them to the end and jumps in them, but says a length that is too short, or 0 after a
    crash, and then they were cut to that or refused. So the length is taken from the last fragments, as far as
    their samples are really in the file. In these files Windows does follow where tracks begin, but says 0 of
    the first piece of sound whatever it is: the second tells. Where it can't jump, it is read from the start.
160. **Playing doesn't wait for a picture.** A jump begins at the last whole picture before, so many are made on
    the way that nobody sees. Each was fetched from the graphics card, which took most of the 1.3 s a jump into
    a 1080p60 file took; now only the last one is: 0.14 s. Up to a second ahead is read on to instead of jumped
    to. Play and Pause give up a picture on its way, and the time is told by the thread of the sound, so the
    playhead moves while the first picture is made.
161. **The Viewer says which track of sound it plays.** Windows begins with one of its own choice: the second in
    files written by its own writer (Shutter's, and the Editor's with the tracks kept apart), heard by recording
    the player's own sound. The Viewer said the first, and now chooses it.
