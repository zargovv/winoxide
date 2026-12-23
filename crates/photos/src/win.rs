//! Photos, with the codecs Windows has and those that were added to it.

use std::path::Path;

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
  CLSID_WICImagingFactory, GUID_ContainerFormatHeif, GUID_ContainerFormatIco,
  GUID_ContainerFormatJpeg, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA,
  IWICBitmapDecoder, IWICBitmapFrameDecode, IWICBitmapSource, IWICColorContext, IWICImagingFactory,
  WICBitmapInterpolationModeFant, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Error, GUID, HSTRING, Interface as _, Result, w};

use crate::fitted;
use crate::turn::Turn;

/// No larger picture is kept on the graphics card, where it takes four bytes a
/// pixel, and more than twice that with the window's copy.
const MOST_PIXELS: f64 = 40e6;
const MOST_SIDE: u32 = 16384;
/// The usual colors of a screen, as Exif numbers them.
const SRGB: u32 = 1;

pub struct Photo {
  /// As the file has it, the right way up.
  pub full: (u32, u32),
  pub size: (u32, u32),
  /// Premultiplied.
  pub bgra: Vec<u8>,
}

/// As large as a photo of that size is ever read.
#[must_use]
pub fn largest(full: (u32, u32)) -> (u32, u32) {
  let pixels = f64::from(full.0) * f64::from(full.1);
  let scale = (MOST_PIXELS / pixels.max(1.0)).sqrt().min(1.0);
  let side = |n: u32| (f64::from(n) * scale) as u32;
  fitted(
    full,
    (side(full.0).min(MOST_SIDE), side(full.1).min(MOST_SIDE)),
  )
}

pub struct Reader {
  factory: IWICImagingFactory,
  /// How large a photo of that size is read at most.
  most: fn((u32, u32)) -> (u32, u32),
}

impl Reader {
  /// Reads photos to be shown. COM has to be started on the thread.
  ///
  /// # Errors
  /// If Windows' imaging isn't there.
  pub fn new() -> Result<Self> {
    Self::with(largest)
  }

  /// Reads them to be kept, however large they are.
  ///
  /// # Errors
  /// As for [`Reader::new`].
  pub fn in_full() -> Result<Self> {
    Self::with(|full| full)
  }

  fn with(most: fn((u32, u32)) -> (u32, u32)) -> Result<Self> {
    // SAFETY: COM is started on this thread.
    let factory =
      unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    Ok(Self { factory, most })
  }

  /// How large a photo is, the right way up. Only the file's head is read.
  ///
  /// # Errors
  /// If Windows can't read it.
  pub fn size(&self, path: &Path) -> Result<(u32, u32)> {
    // SAFETY: as in `read`.
    unsafe {
      let (_, frame, turn) = self.opened(path)?;
      let (mut wide, mut tall) = (0, 0);
      frame.GetSize(&raw mut wide, &raw mut tall)?;
      Ok(turn.size((wide, tall)))
    }
  }

  /// A file's picture, and how it has to be turned.
  unsafe fn opened(&self, path: &Path) -> Result<(GUID, IWICBitmapFrameDecode, Turn)> {
    // SAFETY: as in `read`.
    unsafe {
      let name = HSTRING::from(path.as_os_str());
      let decoder = self.factory.CreateDecoderFromFilename(
        &name,
        None,
        GENERIC_READ,
        WICDecodeMetadataCacheOnDemand,
      )?;
      let container = decoder.GetContainerFormat()?;
      let frame = frame_of(&decoder, container == GUID_ContainerFormatIco)?;
      // That codec turns them itself.
      let exif = if container == GUID_ContainerFormatHeif {
        1
      } else {
        orientation(&frame)
      };
      Ok((container, frame, Turn::of_exif(exif)))
    }
  }

  /// Reads a photo to fit into `room`, or, without one, as large as it is,
  /// turned by so many quarters.
  ///
  /// # Errors
  /// If Windows can't read it.
  pub fn read(&self, path: &Path, room: Option<(u32, u32)>, quarters: u8) -> Result<Photo> {
    // SAFETY: of all the calls here: the objects free themselves, what is asked
    // for goes to variables of our own, and the pixels to a buffer that is as
    // large as is said.
    unsafe {
      let (container, frame, turn) = self.opened(path)?;
      let turn = turn.and_quarters(quarters);
      let (mut wide, mut tall) = (0, 0);
      frame.GetSize(&raw mut wide, &raw mut tall)?;
      let full = turn.size((wide, tall));
      let most = (self.most)(full);
      let size = room.map_or(most, |room| {
        fitted(full, (room.0.min(most.0), room.1.min(most.1)))
      });
      let inner = turn.size(size);

      let mut source: IWICBitmapSource = frame.cast()?;
      // Such a file is read several times faster at half or a quarter of its
      // size, which has to be asked of it directly.
      let early = container == GUID_ContainerFormatJpeg;
      if early {
        source = self.scaled(source, inner)?;
      }
      source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &source)?;
      source = self.colored(&frame, source);
      source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &source)?;
      if !early {
        source = self.scaled(source, inner)?;
      }
      let row = inner.0 * 4;
      let mut bgra = vec![0; row as usize * inner.1 as usize];
      source.CopyPixels(std::ptr::null(), row, &mut bgra)?;
      Ok(Photo {
        full,
        size,
        bgra: turn.apply(bgra, inner),
      })
    }
  }

  unsafe fn scaled(&self, source: IWICBitmapSource, to: (u32, u32)) -> Result<IWICBitmapSource> {
    let (mut wide, mut tall) = (0, 0);
    // SAFETY: as in `read`.
    unsafe {
      source.GetSize(&raw mut wide, &raw mut tall)?;
      if (wide, tall) == to {
        return Ok(source);
      }
      let scaler = self.factory.CreateBitmapScaler()?;
      scaler.Initialize(&source, to.0, to.1, WICBitmapInterpolationModeFant)?;
      scaler.cast()
    }
  }

  /// With the colors meant by the profile in the file, if it has one. Phones
  /// write photos in more colors than screens are usually told.
  unsafe fn colored(
    &self,
    frame: &IWICBitmapFrameDecode,
    source: IWICBitmapSource,
  ) -> IWICBitmapSource {
    let with = || -> Result<IWICBitmapSource> {
      // SAFETY: as in `read`.
      unsafe {
        let mut own = [Some(self.factory.CreateColorContext()?)];
        let mut count = 0;
        frame.GetColorContexts(&mut own, &raw mut count)?;
        let own = own[0].as_ref().filter(|c| count > 0 && is_rgb(c));
        let own = own.ok_or_else(Error::empty)?;
        let screen = self.factory.CreateColorContext()?;
        screen.InitializeFromExifColorSpace(SRGB)?;
        let transform = self.factory.CreateColorTransformer()?;
        transform.Initialize(&source, own, &screen, &GUID_WICPixelFormat32bppBGRA)?;
        transform.cast()
      }
    };
    with().unwrap_or(source)
  }
}

/// Whether a profile is for the colors we have by then: one for print isn't.
unsafe fn is_rgb(context: &IWICColorContext) -> bool {
  let mut length = 0;
  // SAFETY: as in `Reader::read`. First only the length is asked for.
  unsafe {
    let _ = context.GetProfileBytes(&mut [], &raw mut length);
    let mut profile = vec![0; length as usize];
    let read = context.GetProfileBytes(&mut profile, &raw mut length);
    read.is_ok() && profile.get(16..20) == Some(b"RGB ")
  }
}

/// The picture in a file: the first, or of an icon the largest.
unsafe fn frame_of(decoder: &IWICBitmapDecoder, largest: bool) -> Result<IWICBitmapFrameDecode> {
  // SAFETY: as in `Reader::read`.
  unsafe {
    if !largest {
      return decoder.GetFrame(0);
    }
    let all = (0..decoder.GetFrameCount()?).filter_map(|i| decoder.GetFrame(i).ok());
    let wide = |f: &IWICBitmapFrameDecode| {
      let (mut wide, mut tall) = (0, 0);
      let _ = f.GetSize(&raw mut wide, &raw mut tall);
      wide
    };
    all.max_by_key(wide).ok_or_else(Error::empty)
  }
}

/// How the camera was held, as Exif numbers it.
unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
  let mut value = PROPVARIANT::default();
  // SAFETY: as in `Reader::read`.
  let read = unsafe {
    frame
      .GetMetadataQueryReader()
      .and_then(|r| r.GetMetadataByName(w!("System.Photo.Orientation"), &raw mut value))
  };
  read
    .ok()
    .and_then(|()| u16::try_from(&value).ok())
    .unwrap_or(1)
}
