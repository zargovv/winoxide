//! The system itself: workers that watch it and actions that change it.

#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
pub use win::{claim_single_run, perform, perform_elevated, reveal, start};

#[cfg(not(target_os = "windows"))]
mod other;
#[cfg(not(target_os = "windows"))]
pub use other::{claim_single_run, perform, perform_elevated, reveal, start};
