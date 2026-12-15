# Design guidelines

Follows the house design language; this file adds what is Winoxide's own.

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
