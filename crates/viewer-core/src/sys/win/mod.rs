//! Windows: its media engine for videos, its imaging codecs for photos, and
//! textures that both processes have.

mod film;
mod keep;
mod moving;
mod photo;
mod serve;
mod stage;

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::process::Child;
use std::sync::Arc;

use lithe::{SharedTexture, VideoFrame};
use windows::Win32::Foundation::{
  DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE,
};
use windows::Win32::System::Threading::GetCurrentProcess;

pub use serve::show;

/// The process textures come from.
pub struct Source(OwnedHandle);

impl Source {
  pub fn of(child: &Child) -> io::Result<Self> {
    let process = std::os::windows::io::AsHandle::as_handle(child);
    Ok(Self(process.try_clone_to_owned()?))
  }

  /// Takes a texture from it, which then no longer has that handle.
  pub fn take(&self, handle: u64, size: (u32, u32)) -> io::Result<Texture> {
    let mut ours = HANDLE::default();
    // SAFETY: the process is held open, and the handle is one it made for us.
    // If it isn't one, that fails. Ours is written to a variable of our own.
    let ours = unsafe {
      DuplicateHandle(
        HANDLE(self.0.as_raw_handle()),
        HANDLE(handle as usize as *mut core::ffi::c_void),
        GetCurrentProcess(),
        &raw mut ours,
        0,
        false,
        DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE,
      )?;
      // Nobody else has it.
      OwnedHandle::from_raw_handle(ours.0)
    };
    Ok(Texture {
      shared: Arc::new(SharedTexture::new(ours)),
      size,
    })
  }
}

/// A texture the process draws into.
pub struct Texture {
  shared: Arc<SharedTexture>,
  size: (u32, u32),
}

impl Texture {
  /// What is in it now.
  pub fn frame(&self) -> Option<VideoFrame> {
    VideoFrame::shared(self.size.0, self.size.1, self.shared.clone())
  }
}
