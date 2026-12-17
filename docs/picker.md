# The color picker

A tool of Winoxide's, always at hand: `` Alt+` `` at first (chosen under **Shortcuts**), or its button
at the edge of the menu.

## Using it

| | |
|---|---|
| Wheel, `+`, `-` | Brings the pixels closer, from no box at all to 32 times |
| Click, `Enter`, `C` | Copies the color and closes |
| Arrows | Move by one pixel, with `Shift` by ten |
| Right-click, `Space`, `Tab` | The list of formats |
| `Esc`, the shortcut again | Leaves it; in the list, `Esc` goes back to picking |

The card shows the color's name and the formats that were chosen. In the list, a click on any value
copies that one. **Style** goes through the ways a format is written (`#4CC38A`, `#4cc38a`, `4CC38A`,
`0x4CC38A`), **Show** says whether it is on the card, and **Default** is what a click on the screen copies.
There are HEX, RGB, HSL, HSV, CMYK, OKLCH and the name.

## How

- **The screens are frozen** when it opens (`crates/screen`, which Shutter uses too), and a window over
  each shows its picture. So an open menu, a tooltip or a moving video can be picked from, no click
  reaches what is below, and no hook is needed. What was copied is said on the real screen again: the picture
  is gone, and the mouse free, the moment a color is taken.
- **The shortcut** is heard with `RegisterHotKey` on a thread that sleeps (`keys::Hearing`). After it, a key that
  no keyboard has is tapped: the program in front saw only Alt, and would open its menu when that comes up.
- **Nothing is drawn until it is wanted.** gpui starts with the first color, and is given back a minute
  after the last.
- **Names** are the nearest of 287 in Oklab, where distances are as the eye sees them, with the hue counting
  more than the lightness. Grays are only called by grays.

Measured on three screens of 1920 x 1080 with a made-up picture: there after 50 to 60 ms at first and
under 10 ms while it is still warm; 60 MB for all of Winoxide (no app open) once it is given back, and some 230 MB
while the three pictures are up.

## To be aware of

- CMYK is the plain conversion, without a printer's profile.
- On an HDR screen Windows hands out the picture as a program without HDR would see it. The colors are
  that picture's.
- Windows that keep themselves out of screenshots, such as some films and password managers, are black or missing.
- With an administrator's window in front the shortcut works all the same; Windows may not give us
  the keyboard then, but the mouse does.

## Development

`PICKER_DEMO="1:pick; 2:at=300,200; 3:zoom=2; 4:formats; 5:copy=HSL"` scripts it. Steps are `pick`, `at=x,y`,
`step=x,y`, `zoom=n`, `formats`, `show=`, `style=`, `click=`, `copy=` with a format, and `esc`. Such a run
shows a picture of its own instead of the screen, takes no shortcut, and leaves the clipboard and the pointer
alone. `PICKER_TRACE=1` says how long it took to be there.
