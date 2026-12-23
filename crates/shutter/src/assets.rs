//! Compiled-in assets: icons (tinted SVG masks), fonts, cursor art.

pub const ICONS: lithe::assets::Files = lithe::embed!(
  "../../../assets/shutter/icons/",
  "aperture.svg",
  "arrow.svg",
  "blur.svg",
  "check.svg",
  "chevron-down.svg",
  "chevron-right.svg",
  "close.svg",
  "copy.svg",
  "cover.svg",
  "cursor.svg",
  "dropper.svg",
  "edit.svg",
  "ellipse.svg",
  "erase.svg",
  "external.svg",
  "fill.svg",
  "folder.svg",
  "frame.svg",
  "heard.svg",
  "image.svg",
  "info.svg",
  "keyboard.svg",
  "line.svg",
  "loupe.svg",
  "magnet.svg",
  "marker.svg",
  "measure.svg",
  "microphone.svg",
  "nomicrophone.svg",
  "outline.svg",
  "pause.svg",
  "pen.svg",
  "pixelate.svg",
  "play.svg",
  "plus.svg",
  "power.svg",
  "read.svg",
  "record.svg",
  "rect.svg",
  "redo.svg",
  "repeat.svg",
  "roll.svg",
  "save.svg",
  "screen.svg",
  "settings.svg",
  "shadow.svg",
  "step.svg",
  "stop.svg",
  "text.svg",
  "timer.svg",
  "trash.svg",
  "undo.svg",
  "unheard.svg",
  "zoom.svg",
);

/// Inter (chrome, annotation text) and Geist Mono (readouts).
pub const FONTS: [&[u8]; 4] = [
  include_bytes!("../../../assets/shutter/fonts/Inter-Regular.ttf"),
  include_bytes!("../../../assets/shutter/fonts/Inter-Medium.ttf"),
  include_bytes!("../../../assets/shutter/fonts/Inter-SemiBold.ttf"),
  include_bytes!("../../../assets/shutter/fonts/GeistMono-Medium.ttf"),
];

/// Built-in cursor looks: SVG art and its hot spot (on a 32 grid).
pub const CURSOR_ARROW: (&[u8], (f32, f32)) = (
  include_bytes!("../../../assets/shutter/cursors/arrow.svg"),
  (6.0, 3.0),
);
pub const CURSOR_HAND: (&[u8], (f32, f32)) = (
  include_bytes!("../../../assets/shutter/cursors/hand.svg"),
  (11.5, 4.5),
);
pub const CURSOR_BEAM: (&[u8], (f32, f32)) = (
  include_bytes!("../../../assets/shutter/cursors/beam.svg"),
  (16.0, 16.0),
);
