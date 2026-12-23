//! Made-up pictures for trying the recorder out without recording anybody's
//! screen: a bar that goes across once a second, on colors whose numbers are
//! known, and the count of the picture as a row of light and dark squares.

use std::cell::Cell;

use windows::Win32::Graphics::Direct3D11::{
  D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_SUBRESOURCE_DATA,
  D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::{Error, Result};

use super::{Card, now};

/// Red, green, blue and white, a fifth of the width each; the rest is dark.
const COLORS: [[u8; 4]; 5] = [
  [40, 40, 200, 255],
  [40, 160, 40, 255],
  [200, 80, 40, 255],
  [255, 255, 255, 255],
  [30, 30, 30, 255],
];
const SQUARE: u32 = 16;
const BITS: u32 = 16;

pub struct Picture {
  device: ID3D11Device,
  texture: ID3D11Texture2D,
  size: (u32, u32),
  began: i64,
  /// Where the bar was.
  last: Cell<u32>,
  count: Cell<u32>,
}

impl Picture {
  pub fn new(card: &Card, size: (u32, u32)) -> Result<Self> {
    let color = |x: u32| COLORS[(x * 5 / size.0) as usize % 5];
    let row: Vec<u8> = (0..size.0).flat_map(color).collect();
    let all = row.repeat(size.1 as usize);
    let desc = D3D11_TEXTURE2D_DESC {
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
      ..Default::default()
    };
    let data = D3D11_SUBRESOURCE_DATA {
      pSysMem: all.as_ptr().cast(),
      SysMemPitch: size.0 * 4,
      SysMemSlicePitch: 0,
    };
    let mut texture = None;
    let device = card.device.clone();
    // SAFETY: the data has as many rows of that length as is said.
    unsafe {
      device.CreateTexture2D(
        &raw const desc,
        Some(&raw const data),
        Some(&raw mut texture),
      )?;
    }
    Ok(Self {
      device,
      texture: texture.ok_or_else(Error::empty)?,
      size,
      began: now(),
      last: Cell::new(0),
      count: Cell::new(0),
    })
  }

  fn fill(&self, (x, y, w, h): (u32, u32, u32, u32), color: impl Fn(u32) -> [u8; 4]) {
    let row: Vec<u8> = (x..x + w).flat_map(color).collect();
    let all = row.repeat(h as usize);
    let to = D3D11_BOX {
      left: x,
      top: y,
      front: 0,
      right: x + w,
      bottom: y + h,
      back: 1,
    };
    // SAFETY: the box is within the texture, and there is as much data.
    unsafe {
      let Ok(context) = self.device.GetImmediateContext() else {
        return;
      };
      context.UpdateSubresource(
        &self.texture,
        0,
        Some(&raw const to),
        all.as_ptr().cast(),
        w * 4,
        0,
      );
    }
  }

  pub fn next(&self) -> ID3D11Texture2D {
    let (w, h) = self.size;
    let bar = (w / 40).max(2);
    let room = i64::from(w - bar);
    let at = ((now() - self.began) % 1_000_000 * room / 1_000_000) as u32;
    let below = SQUARE * 2;
    if h > below {
      let last = self.last.replace(at);
      let color = |x: u32| COLORS[(x * 5 / w) as usize % 5];
      self.fill((last, below, bar, h - below), color);
      self.fill((at, below, bar, h - below), |_| [0, 200, 255, 255]);
    }
    let n = self.count.replace(self.count.get() + 1);
    if w >= SQUARE * BITS && h >= SQUARE {
      let bit = |x: u32| {
        let on = n >> (BITS - 1 - x / SQUARE) & 1 == 1;
        [[0, 0, 0, 255], [255, 255, 255, 255]][usize::from(on)]
      };
      self.fill((0, 0, SQUARE * BITS, SQUARE), bit);
    }
    self.texture.clone()
  }
}
