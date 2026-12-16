//! Shutter's model, free of any UI: capture-space geometry, the frozen
//! screen's pixels, what can be taken (screens, windows, their parts), the
//! annotation document with its history, drawing constraints and snapping,
//! blur/pixelate effects, auto-measure, the export renderer, settings and
//! the roll of saved captures.

pub mod constrain;
pub mod doc;
pub mod edges;
pub mod effects;
pub mod export;
pub mod geom;
pub mod pixels;
pub mod roll;
pub mod settings;
pub mod targets;

pub use geom::{Grip, Pt, Rect};
