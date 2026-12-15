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

## Explorer (next): dragging must not freeze either side

The stock failure: dragging files onto an app that is slow to answer freezes
that app *and* Explorer. `DoDragDrop` is a modal loop on the thread that
calls it, and each `IDropTarget` call into the other process is synchronous,
so a stuck target holds the source's UI thread.

Required of our Explorer:

- `DoDragDrop` never runs on the window's thread. It gets its own STA, most
  likely in a helper process that can be abandoned, as a blocked COM call
  can't reliably be canceled from outside.
- Data the target asks for is served from that side too, so a target that
  reads slowly can't stall the window.
- Drops *into* our window are accepted at once (`Drop` copies the list of
  paths and returns); the file work starts afterwards.
- Acceptance test: a drop target that sleeps 30 s in `DragOver` and in
  `Drop`. Our window must keep drawing, scrolling and opening folders.

lithe's Windows backend has no outgoing file drags yet; that is the first
piece of work for Explorer.
