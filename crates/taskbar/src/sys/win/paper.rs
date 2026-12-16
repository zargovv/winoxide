//! The wallpaper, for the bar's material. Reads a file and scales it down:
//! not on a window's thread.

use gpui::{Bounds, point, size};
use windows::Win32::Foundation::{GENERIC_READ, RECT};
use windows::Win32::Graphics::Imaging::{
  CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGR, IWICImagingFactory,
  WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
  WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
  DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DesktopWallpaper, IDesktopWallpaper,
};
use windows::core::{HSTRING, PWSTR, Result, w};

use crate::mica::{Fit, Paper};

/// So wide it is read: far more than is left of it after the blur.
const WIDE: f32 = 320.0;

/// What lies behind the windows of a screen. None if there is nothing, or
/// the user turned transparency off.
#[must_use]
pub fn paper(screen: Bounds<f32>, all: Bounds<f32>) -> Option<Paper> {
  if !wanted() {
    return None;
  }
  icons::prepare();
  // SAFETY: plain COM calls on a thread with COM.
  match unsafe { read(screen, all) } {
    Ok(paper) => Some(paper),
    Err(e) => {
      eprintln!("taskbar: no wallpaper: {e}");
      None
    }
  }
}

/// Windows' setting "Transparency effects".
fn wanted() -> bool {
  let (mut on, mut size) = (1u32, 4u32);
  // SAFETY: room for the one number asked for.
  unsafe {
    let _ = RegGetValueW(
      HKEY_CURRENT_USER,
      w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
      w!("EnableTransparency"),
      RRF_RT_REG_DWORD,
      None,
      Some((&raw mut on).cast()),
      Some(&raw mut size),
    );
  }
  on != 0
}

/// # Safety
/// `text` was handed out by COM and isn't used again.
unsafe fn taken(text: PWSTR) -> HSTRING {
  // SAFETY: as promised above.
  unsafe {
    let copy = text.to_hstring();
    CoTaskMemFree(Some(text.as_ptr().cast()));
    copy
  }
}

/// # Safety
/// On a thread with COM.
unsafe fn read(screen: Bounds<f32>, all: Bounds<f32>) -> Result<Paper> {
  // SAFETY: plain COM calls; the buffer is as large as the picture.
  unsafe {
    let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
    let middle = screen.center();
    let mut monitor = HSTRING::new();
    for i in 0..desktop.GetMonitorDevicePathCount()? {
      let id = taken(desktop.GetMonitorDevicePathAt(i)?);
      let r: RECT = desktop.GetMonitorRECT(&id).unwrap_or_default();
      let inside = |v: f32, from: i32, to: i32| v >= from as f32 && v < to as f32;
      if inside(middle.x, r.left, r.right) && inside(middle.y, r.top, r.bottom) {
        monitor = id;
      }
    }
    let (fit, on) = match desktop.GetPosition()? {
      DWPOS_SPAN => (Fit::Cover, all),
      DWPOS_STRETCH => (Fit::Stretch, screen),
      DWPOS_FIT => (Fit::Contain, screen),
      _ => (Fit::Cover, screen),
    };
    let ground = desktop.GetBackgroundColor()?.0.to_le_bytes();
    let ground = [ground[2], ground[1], ground[0]];
    let file = desktop.GetWallpaper(&monitor).map(|f| taken(f));
    let file = file.ok().filter(|f| !f.is_empty());
    let Some(file) = file else {
      // A plain color.
      return Ok(Paper {
        wide: 1,
        tall: 1,
        bgra: vec![ground[0], ground[1], ground[2], 0],
        fit: Fit::Stretch,
        on: screen,
        ground,
      });
    };
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
    let options = WICDecodeMetadataCacheOnDemand;
    let picture = wic
      .CreateDecoderFromFilename(&file, None, GENERIC_READ, options)?
      .GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    picture.GetSize(&raw mut w, &raw mut h)?;
    let by = (WIDE / w.max(1) as f32).min(1.0);
    let small = |v: u32| ((v as f32 * by) as u32).max(1);
    let (w, h) = (small(w), small(h));
    let scaled = wic.CreateBitmapScaler()?;
    scaled.Initialize(&picture, w, h, WICBitmapInterpolationModeFant)?;
    let plain = wic.CreateFormatConverter()?;
    plain.Initialize(
      &scaled,
      &GUID_WICPixelFormat32bppBGR,
      WICBitmapDitherTypeNone,
      None,
      0.0,
      WICBitmapPaletteTypeCustom,
    )?;
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    plain.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
    Ok(Paper {
      wide: w as usize,
      tall: h as usize,
      bgra,
      fit,
      on,
      ground,
    })
  }
}

/// When Windows last made its own copy of the wallpaper.
#[must_use]
pub fn papered() -> Option<std::time::SystemTime> {
  let home = std::env::var_os("APPDATA")?;
  let copy = std::path::Path::new(&home).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
  std::fs::metadata(copy).ok()?.modified().ok()
}

/// The smallest area with all of them in it.
#[must_use]
pub fn around(screens: &[Bounds<f32>]) -> Bounds<f32> {
  let all = screens.iter().copied().reduce(|a, b| a.union(&b));
  all.unwrap_or(Bounds::new(point(0.0, 0.0), size(1.0, 1.0)))
}
