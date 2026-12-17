# The cursor kept on a screen

A tool of Winoxide's, always at hand. Its shortcut (`Ctrl+Alt+Home` at first) keeps the cursor on the screen it is on, and lets it go
the next time.

## Where it is

It has a button at the edge of Winoxide's menu, lit while the cursor is kept, and Start on the
taskbar has a small lock on it then. Its shortcut is chosen under **Shortcuts** in that menu;
with none, it takes no key from anybody. It has no switch: waiting costs one thread that sleeps.

## How

- **`ClipCursor`**, which is what Windows has for it. No hook sits between the mouse
  and the programs, so nothing is slower.
- Windows lets the cursor out whenever another window comes to the front. So it is
  put back then, and looked at four times a second while it is kept.
- **Only what Windows let out is put back.** If the cursor is in some other, smaller
  place, a game has put it there, and that stays (`pen.rs`).
- **`RegisterHotKey`** for the shortcut. Windows gives each to one program only: one that
  another program has is refused in the window, and said in a notification if it is
  found out at the start.
- A thread of its own with an invisible window does all this. There is no gpui.

## When it goes free

The shortcut, its button in Winoxide's menu, Winoxide's end, and the screen being unplugged (which is said). It never keeps the
cursor by itself at the start. A screen that moves or has another size keeps it.

## To be aware of

- `Ctrl+Alt+Delete` and the lock screen always let the cursor out; it is put back
  afterward.
- A program in front that runs as administrator: not tried yet.
