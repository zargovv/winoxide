//! The graphics card, and the textures on it that the window draws.

use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE, HMODULE, S_OK};
use windows::Win32::Graphics::Direct3D::{
  D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
  D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
  D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ,
  D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX,
  D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
  D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
  ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
  CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIKeyedMutex, IDXGIOutput, IDXGIResource1,
};
use windows::core::{Error, Interface as _, PCWSTR, Result};

/// How long to wait for the window to have copied a picture.
const PATIENCE: u32 = 50;

pub struct Stage {
  pub device: ID3D11Device,
  context: ID3D11DeviceContext,
  /// A screen on it, for its pace.
  pub output: Option<IDXGIOutput>,
}

impl Stage {
  /// On the adapter our windows are drawn with, which is the first that can:
  /// no other could open the textures.
  pub fn new() -> Result<Self> {
    // SAFETY: makes an object that frees itself.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    for i in 0.. {
      // SAFETY: fails after the last.
      let adapter = unsafe { factory.EnumAdapters(i)? };
      let video = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
      let made = [video, D3D11_CREATE_DEVICE_BGRA_SUPPORT]
        .into_iter()
        .find_map(|flags| device(&adapter, flags).ok());
      let Some((device, context)) = made else {
        continue;
      };
      // The media engine draws on threads of its own.
      let threads: ID3D10Multithread = device.cast()?;
      // SAFETY: a setting of our own device.
      let _ = unsafe { threads.SetMultithreadProtected(true) };
      return Ok(Self {
        // SAFETY: fails if there is no screen on it.
        output: unsafe { adapter.EnumOutputs(0) }.ok(),
        device,
        context,
      });
    }
    Err(Error::empty())
  }

  /// One the window has too.
  pub fn texture(&self, size: (u32, u32)) -> Result<Shared> {
    let shared = D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0;
    let texture = self.make(&D3D11_TEXTURE2D_DESC {
      MiscFlags: shared as u32,
      ..drawable(size)
    })?;
    let resource: IDXGIResource1 = texture.cast()?;
    // SAFETY: a handle for whoever may open this process; without a name
    // nobody finds it.
    let handle = unsafe { resource.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null())? };
    Ok(Shared {
      lock: texture.cast()?,
      texture,
      handle: Some(handle),
      size,
    })
  }

  /// One to draw into that nobody else has.
  pub fn own(&self, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    self.make(&drawable(size))
  }

  fn make(&self, desc: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: the description and where the texture goes are our own.
    unsafe {
      self
        .device
        .CreateTexture2D(desc, None, Some(&raw mut texture))?;
    }
    texture.ok_or_else(Error::empty)
  }

  /// The pixels of a texture of that size, four bytes each.
  pub fn read(&self, texture: &ID3D11Texture2D, size: (u32, u32)) -> Result<Vec<u8>> {
    let copy = self.make(&D3D11_TEXTURE2D_DESC {
      Usage: D3D11_USAGE_STAGING,
      BindFlags: 0,
      CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
      ..drawable(size)
    })?;
    let row = size.0 as usize * 4;
    let mut all = Vec::with_capacity(row * size.1 as usize);
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: both textures are as large as is said, and what is mapped has as
    // many rows, each `RowPitch` after the one before. It is read before it is
    // given back.
    unsafe {
      self.context.CopyResource(&copy, texture);
      self
        .context
        .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
      for y in 0..size.1 as usize {
        let from = mapped
          .pData
          .cast::<u8>()
          .add(y * mapped.RowPitch as usize)
          .cast_const();
        all.extend_from_slice(std::slice::from_raw_parts(from, row));
      }
      self.context.Unmap(&copy, 0);
    }
    Ok(all)
  }

  /// Puts pixels into a texture of that size: premultiplied, four bytes each.
  pub fn fill(&self, shared: &Shared, bgra: &[u8]) -> Result<bool> {
    let row = shared.size.0 * 4;
    debug_assert_eq!(bgra.len(), row as usize * shared.size.1 as usize);
    shared.draw(|texture| {
      // SAFETY: there are as many rows of that length as the texture has.
      unsafe {
        self
          .context
          .UpdateSubresource(texture, 0, None, bgra.as_ptr().cast(), row, 0);
      }
      Ok(())
    })
  }
}

fn drawable(size: (u32, u32)) -> D3D11_TEXTURE2D_DESC {
  D3D11_TEXTURE2D_DESC {
    Width: size.0,
    Height: size.1,
    MipLevels: 1,
    ArraySize: 1,
    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
    SampleDesc: DXGI_SAMPLE_DESC {
      Count: 1,
      Quality: 0,
    },
    Usage: D3D11_USAGE_DEFAULT,
    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
    CPUAccessFlags: 0,
    MiscFlags: 0,
  }
}

fn device(
  adapter: &IDXGIAdapter,
  flags: windows::Win32::Graphics::Direct3D11::D3D11_CREATE_DEVICE_FLAG,
) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
  let levels = [
    D3D_FEATURE_LEVEL_11_1,
    D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_10_1,
  ];
  let (mut device, mut context) = (None, None);
  // SAFETY: what is asked for goes to variables of our own.
  unsafe {
    D3D11CreateDevice(
      adapter,
      D3D_DRIVER_TYPE_UNKNOWN,
      HMODULE::default(),
      flags,
      Some(&levels),
      D3D11_SDK_VERSION,
      Some(&raw mut device),
      None,
      Some(&raw mut context),
    )?;
  }
  device.zip(context).ok_or_else(Error::empty)
}

/// A texture that the window has too.
pub struct Shared {
  texture: ID3D11Texture2D,
  lock: IDXGIKeyedMutex,
  /// For the window, until it was told.
  handle: Option<HANDLE>,
  pub size: (u32, u32),
}

impl Shared {
  /// The handle, which the window closes.
  pub fn give(&mut self) -> Option<u64> {
    self.handle.take().map(|h| h.0 as usize as u64)
  }

  /// Draws into it while the window doesn't look. False if the window looked
  /// for too long.
  pub fn draw(&self, with: impl FnOnce(&ID3D11Texture2D) -> Result<()>) -> Result<bool> {
    // SAFETY: the texture's own mutex. Asked directly, as a timeout is a
    // success that only its number tells from having it.
    let held = unsafe {
      (windows::core::Interface::vtable(&self.lock).AcquireSync)(
        windows::core::Interface::as_raw(&self.lock),
        0,
        PATIENCE,
      )
    };
    if held != S_OK {
      held.ok()?;
      return Ok(false);
    }
    let drawn = with(&self.texture);
    // SAFETY: we have it.
    unsafe { self.lock.ReleaseSync(0)? };
    drawn.map(|()| true)
  }
}

impl Drop for Shared {
  fn drop(&mut self) {
    if let Some(handle) = self.handle.take() {
      // SAFETY: nobody was told of it.
      let _ = unsafe { CloseHandle(handle) };
    }
  }
}
