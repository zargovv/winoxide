# Design guidelines

Follows the house design language; this file adds what is Winoxide's own.

## Both

- **Menus** follow Windows 11's: icon actions in a strip nearest the pointer,
  groups, shortcuts on the right. They open right and down from the pointer
  and turn only at the window's edge. Every opening is a menu of its own: a
  second one grows where it was asked for while the first folds where it was.
- **Rows cascade** when a page or folder arrives: 18 ms apart, the visible
  ones only, at most 14 steps. New data never replays it.
- **The chosen row** has a tint and an accent mark that slides to the next.
- **Folding uncovers.** The rows below slide away and the ones inside are
  revealed by them, at the same speed; nothing appears or goes at once.
- **Mica** behind the title bar and the sidebar, lighter under the page. It
  fades out when the window loses focus. Menus are solid: blurring what is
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
- Ending a Windows process asks once more, in the same button.
- Units are always shown. Disk traffic per process includes network and
  pipes as Windows counts it, so the column is called I/O, not Disk.

**Deliberate exception:** graphs and figures step once per sample instead of
gliding. A tool that measures load must not draw 60 times a second to show
one new number. The same goes for lines that a new sample reorders: they glide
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
The sidebar holds the places the user pinned, then the drives.

**Rules**

- A folder that answers late says which disk is being waited for, and Back
  works meanwhile.
- A drag always says in words what letting go will do ("Move to Music").
- Rows are keyed by name, never position. The selection survives a refresh.
- Delete means the Recycle Bin. There is no permanent delete.
- What we don't do yet is one click away in Windows Explorer.
