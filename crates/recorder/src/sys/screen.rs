//! What a screen shows, as a texture, whenever it changes. Windows draws it
//! together for us, whatever the screen's own way of showing it is, leaves
//! out windows that ask for it, and puts the pointer in if it is wanted.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
  Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
  GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::WinRT::Direct3D11::{
  CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Interface as _, Result, factory};

use super::Card;
use super::card::Picture;
use crate::wire::Area;

/// The newest picture is held while the next one is drawn, and one more is
/// for a slow moment.
const PICTURES: i32 = 3;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// The device, for the thread that Windows tells of new pictures.
struct ForThreads(IDirect3DDevice);

// SAFETY: it is free-threaded, and the card it is of is guarded for threads
// (`editor_core::sys::win::reader::card`).
unsafe impl Send for ForThreads {}

impl ForThreads {
  fn get(&self) -> &IDirect3DDevice {
    &self.0
  }
}

type Newest = Arc<Mutex<Option<Direct3D11CaptureFrame>>>;

pub struct Screen {
  /// In its own pixels.
  pub size: (u32, u32),
  from: Source,
}

enum Source {
  Windows {
    newest: Newest,
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
  },
  MadeUp(Picture),
}

/// A picture of the screen, which stays as it is while this is kept.
pub struct Look<'a> {
  pub texture: ID3D11Texture2D,
  _held: Option<MutexGuard<'a, Option<Direct3D11CaptureFrame>>>,
}

/// Windows draws a yellow line around what is recorded. Windows 11 lets go of
/// it if its privacy settings allow that to apps; Windows 10 always draws it.
fn without_border(session: &GraphicsCaptureSession) -> Result<()> {
  let may = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)?;
  may.get()?;
  session.SetIsBorderRequired(false)
}

impl Screen {
  /// The screen that is at this place.
  ///
  /// # Errors
  /// If Windows doesn't let it be recorded, or is older than 2004.
  pub fn open(card: &Card, at: Area, pointer: bool) -> Result<Self> {
    let middle = POINT {
      x: at.x + at.w / 2,
      y: at.y + at.h / 2,
    };
    let of = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    // SAFETY: takes numbers; there is always a nearest screen.
    let item = unsafe {
      let screen = MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST);
      of.CreateForMonitor(screen)?
    };
    Self::of(card, &item, pointer)
  }

  /// Anything that Windows can record.
  ///
  /// # Errors
  /// As for [`Self::open`].
  pub fn of(card: &Card, item: &GraphicsCaptureItem, pointer: bool) -> Result<Self> {
    let dxgi: IDXGIDevice = card.device.cast()?;
    // SAFETY: a device that lives for the call.
    let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
    let size = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, FORMAT, PICTURES, size)?;
    let device = ForThreads(device);
    let newest = Newest::default();
    let slot = newest.clone();
    let mut now = size;
    pool.FrameArrived(&TypedEventHandler::new(
      move |pool: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
        let Some(pool) = pool.as_ref() else {
          return Ok(());
        };
        let frame = pool.TryGetNextFrame()?;
        let is = frame.ContentSize()?;
        if is != now {
          // The screen was given another resolution: what is seen of the part
          // from now on is what is there.
          now = is;
          pool.Recreate(device.get(), FORMAT, PICTURES, is)?;
          return Ok(());
        }
        let old = slot
          .lock()
          .unwrap_or_else(PoisonError::into_inner)
          .replace(frame);
        // Given back at once, for the next picture.
        old.map_or(Ok(()), |old| old.Close())
      },
    ))?;
    let session = pool.CreateCaptureSession(item)?;
    session.SetIsCursorCaptureEnabled(pointer)?;
    let _ = without_border(&session);
    session.StartCapture()?;
    let SizeInt32 { Width, Height } = size;
    Ok(Self {
      size: (Width.max(1) as u32, Height.max(1) as u32),
      from: Source::Windows {
        newest,
        session,
        pool,
      },
    })
  }

  /// One that shows made-up pictures.
  ///
  /// # Errors
  /// If there is no memory for them.
  pub fn made_up(card: &Card, at: Area) -> Result<Self> {
    let size = (at.w.max(1) as u32, at.h.max(1) as u32);
    Ok(Self {
      size,
      from: Source::MadeUp(Picture::new(card, size)?),
    })
  }

  /// What it shows now. None if nothing was drawn yet.
  ///
  /// # Errors
  /// If the graphics card is gone.
  pub fn look(&self) -> Result<Option<Look<'_>>> {
    match &self.from {
      Source::MadeUp(picture) => Ok(Some(Look {
        texture: picture.next(),
        _held: None,
      })),
      Source::Windows { newest, .. } => {
        let held = newest.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(frame) = held.as_ref() else {
          return Ok(None);
        };
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the texture of a frame that is held.
        let texture = unsafe { access.GetInterface()? };
        Ok(Some(Look {
          texture,
          _held: Some(held),
        }))
      }
    }
  }
}

impl Drop for Screen {
  fn drop(&mut self) {
    if let Source::Windows { session, pool, .. } = &self.from {
      let _ = session.Close();
      let _ = pool.Close();
    }
  }
}

/// An area as Windows writes it.
pub(super) fn rect(a: Area) -> RECT {
  RECT {
    left: a.x,
    top: a.y,
    right: a.x + a.w,
    bottom: a.y + a.h,
  }
}
