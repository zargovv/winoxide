//! Titles as pictures: Windows lays the words out and draws them.

use windows::Win32::Graphics::Direct2D::Common::{
  D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
  D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
  D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
  D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
  DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
  DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
  DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
  CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
  WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BOOL, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::compose::{self, Still};
use crate::model::{Style, Title};

/// The first of these there is: Windows 11's, and Windows 10's.
const FONTS: [PCWSTR; 2] = [w!("Segoe UI Variable Display"), w!("Segoe UI")];
/// Letters are so high at a scale of 1, as a share of the frame.
const LETTERS: f32 = 0.085;
/// Words are broken into lines at so much of the frame's width.
const WIDEST: f32 = 0.9;
/// Room around the words, for the plate or the shadow, in heights of letters.
const ROOM: (f32, f32) = (0.55, 0.3);
/// No side of a drawing is longer: a larger one is made larger afterwards.
const MOST: f32 = 4096.0;

pub struct Writer {
  imaging: IWICImagingFactory,
  drawing: ID2D1Factory,
  writing: IDWriteFactory,
  font: PCWSTR,
}

/// A title drawn, and how large it is in the frame at a scale of 1.
pub struct Written {
  pub still: Still,
  pub whole: (f32, f32),
}

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
  let part = |by: u32| ((rgb >> by) & 0xFF) as f32 / 255.0;
  D2D1_COLOR_F {
    r: part(16),
    g: part(8),
    b: part(0),
    a,
  }
}

impl Writer {
  /// COM has to be started on the thread.
  ///
  /// # Errors
  /// If Windows can't draw.
  pub fn new() -> Result<Self> {
    // SAFETY: plain creation; what is asked for goes to variables of our own.
    unsafe {
      let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
      let mut fonts = None;
      writing.GetSystemFontCollection(&raw mut fonts, false)?;
      let there = |name: PCWSTR| {
        let (mut at, mut is) = (0, BOOL(0));
        let found = fonts
          .as_ref()
          .map(|f| f.FindFamilyName(name, &raw mut at, &raw mut is));
        found.is_some_and(|r| r.is_ok()) && is.as_bool()
      };
      let font = FONTS.into_iter().find(|f| there(*f)).unwrap_or(FONTS[1]);
      Ok(Self {
        imaging: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
        drawing: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
        writing,
        font,
      })
    }
  }

  /// The words laid out for letters so high, and how much room they take.
  fn lay_out(
    &self,
    text: &str,
    letters: f32,
    wide: f32,
  ) -> Result<(IDWriteTextLayout, (f32, f32))> {
    // SAFETY: as in `new`.
    unsafe {
      let format = self.writing.CreateTextFormat(
        self.font,
        None,
        DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        letters,
        w!(""),
      )?;
      format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
      let text: Vec<u16> = text.encode_utf16().collect();
      let layout = self.writing.CreateTextLayout(&text, &format, wide, 1e5)?;
      let mut m = DWRITE_TEXT_METRICS::default();
      layout.GetMetrics(&raw mut m)?;
      // Only as wide as the words are.
      let size = (
        m.widthIncludingTrailingWhitespace.min(wide).ceil(),
        m.height.ceil(),
      );
      layout.SetMaxWidth(size.0.max(1.0))?;
      Ok((layout, size))
    }
  }

  /// Draws a title for a frame, as large as it is seen at `scale`.
  ///
  /// # Errors
  /// If Windows can't: it is out of memory.
  pub fn title(&self, t: &Title, frame: (u32, u32), scale: f32) -> Result<Written> {
    let (wide, high) = (frame.0 as f32, frame.1 as f32);
    // Of a tall frame the width counts: words are as readable as in a wide one.
    let at_one = high.min(wide * 1.2) * LETTERS;
    let room = |letters: f32| ((letters * ROOM.0).ceil(), (letters * ROOM.1).ceil());
    // An empty title keeps its height, to be found again.
    let text = if t.text.trim().is_empty() {
      "\u{2026}"
    } else {
      &t.text
    };
    // Laid out once at a scale of 1: how large it will be.
    let (_, one) = self.lay_out(text, at_one, wide * WIDEST)?;
    let most = MOST / (one.0.max(one.1) + 2.0 * room(at_one).0);
    let scale = scale.min(most).max(8.0 / at_one);
    let letters = at_one * scale;
    let (layout, words) = self.lay_out(text, letters, wide * WIDEST * scale)?;
    let away = room(letters);
    let size = (words.0 + 2.0 * away.0, words.1 + 2.0 * away.1);
    let points = (size.0.ceil() as u32, size.1.ceil() as u32);
    // SAFETY: as in `new`; the pixels go to a buffer as large as is said.
    unsafe {
      let paper: IWICBitmap = self.imaging.CreateBitmap(
        points.0,
        points.1,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapCacheOnLoad,
      )?;
      let how = D2D1_RENDER_TARGET_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
          format: DXGI_FORMAT_B8G8R8A8_UNORM,
          alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..D2D1_RENDER_TARGET_PROPERTIES::default()
      };
      let on = self
        .drawing
        .CreateWicBitmapRenderTarget(&paper, &raw const how)?;
      draw(&on, t, &layout, size, away, letters)?;
      let row = points.0 * 4;
      let mut bgra = vec![0; row as usize * points.1 as usize];
      paper.CopyPixels(std::ptr::null(), row, &mut bgra)?;
      if t.style == Style::Shadow {
        let points = (points.0 as usize, points.1 as usize);
        let by = (letters * 0.045).round() as usize;
        compose::shade(
          &mut bgra,
          points,
          by.max(1),
          (letters * 0.03) as usize,
          0.85,
        );
      }
      Ok(Written {
        still: Still::from_bgra(&bgra, points),
        whole: (size.0 / scale, size.1 / scale),
      })
    }
  }
}

/// The plate, if it has one, and the words.
///
/// # Safety
/// The target is not being drawn on.
unsafe fn draw(
  on: &ID2D1RenderTarget,
  t: &Title,
  layout: &IDWriteTextLayout,
  size: (f32, f32),
  away: (f32, f32),
  letters: f32,
) -> Result<()> {
  // SAFETY: a target of ours, begun and ended here.
  unsafe {
    on.BeginDraw();
    on.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    if t.style == Style::Plate {
      let brush = on.CreateSolidColorBrush(&color(0x0010_1114, 0.72), None)?;
      let round = letters * 0.28;
      let plate = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
          left: 0.0,
          top: 0.0,
          right: size.0,
          bottom: size.1,
        },
        radiusX: round,
        radiusY: round,
      };
      on.FillRoundedRectangle(&raw const plate, &brush);
    }
    let brush = on.CreateSolidColorBrush(&color(t.color, 1.0), None)?;
    let at = Vector2 {
      X: away.0,
      Y: away.1,
    };
    on.DrawTextLayout(at, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
    on.EndDraw(None, None)
  }
}
