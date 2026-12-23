# Shutter — design guideline

Shutter follows the user's design language (`~/.claude/skills/design-language`):
springs only, interruptible and non-blocking motion, morphing transients,
blur/scale content swaps, weight, SVG first. It is built on **lithe**
(`/root/local/lithe`), whose guide is the *how*. This file adds Shutter's own
identity and the decisions built on it. Keep it current.

It was a program of its own and is now a plugin of Winoxide: the tray icon, starting
with Windows and quitting are Winoxide's. What it offers is in
Winoxide's menu, beside its row.

## 1. Idea

A camera does three things: you **frame**, the **shutter** opens and closes,
the picture **develops**. Shutter is that, for the screen:

- **Frame.** Print Screen freezes the moment (the capture is taken *before*
  anything of ours is drawn) and lays it under a darkroom veil. Wherever the
  pointer goes, **viewfinder brackets** (four L-shaped corners, no box) spring
  to the thing under it: a button, a pane, a window, a whole screen. What the
  brackets hold is what a click takes.
- **Shutter.** Taking the picture is an **iris**: the veil outside the frame
  closes in a little and opens again, once, on a playful spring. That is the
  only place the playful spring is used.
- **Develop.** What was taken is already in the clipboard and on disk. You
  may keep working on it (draw, write, number, blur); the clipboard and the
  file keep up. When you are done, the picture shrinks and flies to the tray,
  where the **roll** (recent captures) lives.

Tagline: **"Frame it. Take it."**

## 2. Signature moments

1. **Brackets** (signature motion). One set of four corners, one `rect` spring
   (`DEFAULT` while hovering, `SNAPPY` while dragging). They never jump between
   targets: from a button to its window they *grow*, back again they *shrink*,
   velocity kept. Their arms scale with the frame (`clamp(w/6, 10, 28)` px).
   The size readout rides on the lower-left corner and rolls its digits.
2. **Iris** (signature SVG + motion). The mark is a six-blade aperture whose
   opening is a rounded hexagon. On capture the outside veil darkens 0.45 →
   0.7 → 0.45 (`PLAYFUL`) while the brackets kick inward 4 px and bounce back.
3. **To the roll.** Closing after a capture: the frame (the picture itself,
   annotations included) springs smaller toward the tray corner with a motion
   blur from its velocity, and the veil lifts at the same time. Nothing waits:
   a new Print Screen during the flight starts a new session at once.

## 3. Interaction model (rethought, not copied)

| Usual pattern | Shutter |
| --- | --- |
| Choose "window / region / full screen" mode first | No modes. Point: the brackets take what is under the pointer (element, window, screen). **Wheel** (or `Tab` / `Shift+Tab`) walks *out* to the parent / *in* to the child, for when the smallest thing is not the one wanted. Click takes it; drag draws your own frame instead. |
| Copy on release *or* keep editing (pick one) | **Both.** On release the frame is copied and saved at once, and stays up, editable. Every edit re-copies (after the hand lets go). `Esc`/`Enter`/double-click are "done". A frame is never lost by closing. |
| Separate crop handles + a "move" mode | The frame is a pinned object: drag an edge or corner to resize (the cursor says so), drag inside with no tool to move it, arrows nudge 1 px (Shift: 10), Alt+arrows resize. Pulling a corner past the screen edge rubber-bands. |
| Tool palette in a fixed corner | The **dock** hangs off the frame (below, or above/inside when there is no room) and travels with it on a spring. Tools are one key each. Each tool button *becomes* its style panel (anchored expansion; a right-click on the button opens it, as does its key pressed twice): colours, width, radius, fill, font, size and that tool's **presets**. |
| Modal text box | Text is written in place: click with T, type; the text box grows as you type. Its style is the text tool's panel. |
| Numbered markers via a counter dialog | **Steps**: every click drops the next number; drag while placing to pull a pointer tail. Deleting one renumbers the rest (they roll). |
| Mouse cursor always / never in shots | Not in the shot by default. The **cursor** tool (`C`) places the cursor you had, where it was, as an object: move it, scale it, or swap its look (arrow, hand, text beam) in its panel. |
| Zoom with a separate magnifier app | `Ctrl+wheel` / `Ctrl+=` / `Ctrl+-` zoom the whole frozen screen about the pointer, `Ctrl+0` resets; `Space`+drag or middle-drag pans. The **loupe** follows the pointer: a pixel grid, the pixel's position and colour; `K` copies that colour as hex. |
| A ruler app | **Measure** (`M`): drag a box, see W × H, the diagonal and its angle. Hold `M` (or `Alt` with no tool) for **auto-measure**: rays from the pointer to the nearest colour edges, distances shown. |
| Constraints with hidden modifier rules | As in drawing apps, combinable, live (press/release mid-drag): `Shift` constrains (square/circle, 15° lines), `Alt` grows from the centre, `Space` moves what is being drawn, `Ctrl` snaps (snapping is the secondary option: free by default; the "Snap without Ctrl" setting swaps the two). A hint strip names the modifiers held. |
| Hide something: blur it, or paint a box over it by hand | **Erase** (`W`): drag a box and what was in it is rebuilt from what surrounds it (edges read just outside, cleaned by a running median, then the smoothest surface that meets them), so text on flat colour, gradients or a window's background simply goes. **Cover** (`O`): a flat box in the colour where the drag began. |
| Tray icon + settings window | **One menu, two panels.** Winoxide's menu has every action, with its keys: frame, frame in 3 seconds, this screen, same area, open the folder. What needs more than a row is a panel at the pointer: **Recent pictures** (a grid; click copies and says so, double-click opens, right-click shows it in its folder) and **Settings**. |

**A panel** opens at the pointer, toward the room there is, over the taskbar if
need be. It grows out of the pointer and folds back into it. It closes with `Esc`,
with a click anywhere else, or when something else takes over. If the screen is too
low for it, it scrolls. Settings are in the order they matter: taking, keeping,
shortcuts, language.

Snapping (hold `Ctrl`): a moving edge snaps within 6 screen px to the frame's
edges and centre, other objects' edges and centres, and the edges of detected
windows/elements. A snapped guide is drawn as a thin amber line.

Nothing waits for an animation. Input acts on the model at once.

**The text in a picture** (the dock's "Copy the text", `Ctrl+T`) goes to the clipboard as text: what the frame
shows, in the lines it is in there. Windows reads it, on this computer (`crates/words`), in the languages the user has.

**Recording.** The frame that takes a picture also records: `Ctrl+Shift+Print Screen`, or "Record something" in the
menu, frames as ever and the click begins. From then on:

- A thin line is around what is recorded, and a **small bar** beside it: how long it is, the computer's sound, the
  microphone, pause, stop. Neither is in the recording. The bar can be dragged away, and stands on the
  frame's inside only where there is no room outside.
- The same shortcut stops it. The file is kept in the pictures' folder and put on the clipboard; the
  bar says so, leads to it, to the Editor and the folder, and folds away by itself.
- Sound can be switched on and off meanwhile. The microphone is off until it is chosen, and the choice is kept.
- Recordings are never tidied away as old pictures are.
- Whatever becomes of Winoxide, what was recorded is put into its file (`crates/recorder`, decision 148).
- Windows 10, and Windows 11 where its privacy settings say so, draws a yellow line around the screen that is
  captured. It isn't in the recording.

## 4. Colour

The overlay sits on top of arbitrary screens, so its chrome is always the
**darkroom** (dark smoked glass). The panels are
Winoxide's: its surfaces, text, font and corners (`look`), light or dark as Windows is,
with the safelight as their accent.

| Token | Darkroom (overlay) | Panels, when light |
| --- | --- | --- |
| `surface` | `#1A1918` @ 0.86 + blur | Winoxide's |
| `raised` | `#262422` | Winoxide's |
| `hairline` | white @ 0.10 | Winoxide's |
| `text` | `#F3F0EC` | Winoxide's |
| `text_dim` | `#A39E97` | Winoxide's |
| `accent` (safelight) | `#FFB547` | `#C2780A` |
| `veil` | black @ 0.45 | — |
| `danger` | `#FF6B5E` | `#D2402F` |

Brackets are white with a 1 px black @ 0.5 contact line (legible on any
screen). The accent is for what is *active*: the selected tool, snapping
guides, measurements, focus.

Annotation inks (user content, not chrome): marker red `#F2493B`, safelight
`#FFB547`, leaf `#34C77B`, sky `#3B8BF6`, violet `#8E6CF0`, magenta `#E9489D`,
white `#FFFFFF`, ink `#151515`. Default: marker red.

## 5. Type

- Inter (Regular / Medium / SemiBold, static TTFs, bundled) for the overlay:
  11 / 12 / 13 / 15 px.
- Geist Mono Medium for readouts (sizes, positions, colours): tabular, so
  rolling digits never shift.
- Annotation text: Inter SemiBold by default; any installed font can be chosen.

## 6. Shape and material

- Dock and its panels: radius 12 (rows 8, chips 6), `surface` with a real
  blur where the platform has it, a hairline overlay (never `border_1`), and two
  shadows (contact 1 px, ambient 24 px @ 0.35).
- Frame handles are invisible until near: the edges and corners are hit areas
  (10 px), the cursor changes, and the bracket under the pointer thickens.
- Icons: SVG, 20 grid, 1.5 stroke, round caps, `currentColor`.

## 7. Motion map

| What | How |
| --- | --- |
| Brackets between targets | `rect` spring, `DEFAULT`; `SNAPPY` while the user drags |
| Veil in, out | spring 0 → 0.45 `DEFAULT` |
| Capture iris | veil kick + brackets inset kick, `PLAYFUL` |
| Dock following the frame | `rect`/`px` springs, `DEFAULT` |
| Tool button → style panel | `Expansion`, `MORPH`, one spring per tool |
| Pointer → panel | `Expansion`, `MORPH`; content late; its height follows the pictures, `DEFAULT` |
| Selected tool | pill slides (`DEFAULT`), icon tint `SNAPPY` |
| Zoom / pan | `px` springs on scale and offset (`DEFAULT`); a pan by hand is 1:1 (`set`), let go with velocity |
| Loupe | follows the pointer 1:1; flips sides near an edge on `SNAPPY` |
| Step numbers renumbering | `rolling_number` |
| Hover, press | `hp`, `press_scale(press, 0.06)` on icon buttons |
| Close after capture | frame → tray, `MORPH`, motion blur from velocity |

Reduced motion (`SHUTTER_REDUCED_MOTION` or the OS setting): no iris kick, no
flight; fades only.

## 8. Platform

- Windows first. Overlay windows are borderless, topmost, one per monitor at
  each monitor's own DPI (per-monitor-v2 aware); a frame may span monitors.
- The panels' window is a transparent topmost tool window over the monitor
  with the pointer. It takes input only over the panel (a window
  region): everything else reaches the windows below, and a press there closes
  it (it loses activation), like a native menu.
- Closing a capture (Done, Esc, copy and close) gives the screen back at once:
  the overlays stop showing the frozen screen (the live one shows through),
  become click-through (layered + transparent) and hand the keyboard back to
  the window that had it, while the picture flies to the tray on top. The
  next capture takes input again (`place_overlay` clears those styles).
- Linux builds run with a synthetic capture, for development only.

## 9. Language

Shutter speaks English and Russian (`crates/shutter/src/i18n.rs`). It follows
the Windows display language by default; Settings → Language picks one, each
language written in its own script, and the change applies at once (panels,
dock, overlay, notifications). Winoxide's menu is English.

- Every string the user reads is a field of `Text`; a language missing one
  doesn't compile. Anything that changes with a number or a thing is a
  function (`pictures(n)` with Russian's three plural forms, tool names).
- Not translated: key names (`PrtSc`, `Ctrl+Z`), file names
  (`Shutter 2026-12-06 at 14.03.22.png`, so sorting never changes), and the
  name Shutter.
- Russian runs about a third longer: keep labels short rather than widening
  surfaces ("Та же область", not "Ту же область снова"), and check the
  Settings and the tool panels in both languages after any change.

## Development

- `SHUTTER_DEMO="0.1:card; 0.5:frame; 1.2:draw 150,110,1450,860; 1.8:tool rect"` scripts it once
  it is switched on. Steps are `frame`, `take`, `tool <icon>`, `style <icon>`,
  `draw x0,y0,x1,y1`, `esc`, `done`, `panel pictures|settings [x,y]`. `card` shows a test
  picture instead of the real screen. Such a run never touches the clipboard and saves to
  `%TEMP%\Shutter dev`. `SHUTTER_TRACE=1` logs sessions and exports to stderr.
- `WINOXIDE_DEMO="1:on=shutter"` switches it on.
- Windows are placed (`platform::place_overlay`) from a spawned task, never inside a gpui
  update.
