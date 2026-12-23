//! Media with Windows' codecs.

pub mod film;
pub mod layers;
pub mod play;
pub mod reader;
pub mod words;
pub mod write;

/// Words for what went wrong.
#[must_use]
pub fn explain(e: &windows::core::Error) -> String {
  const NOT_FOUND: [i32; 2] = [0x8007_0002_u32.cast_signed(), 0x8007_0003_u32.cast_signed()];
  const REFUSED: i32 = 0x8007_0005_u32.cast_signed();
  const IN_USE: i32 = 0x8007_0020_u32.cast_signed();
  // No codec, or not for this kind of stream.
  const NO_CODEC: [i32; 3] = [
    0xC00D_5212_u32.cast_signed(),
    0xC00D_36B4_u32.cast_signed(),
    0xC00D_36C4_u32.cast_signed(),
  ];
  let code = e.code().0;
  if NOT_FOUND.contains(&code) {
    "The file isn't there anymore".into()
  } else if code == REFUSED {
    "You don't have permission for this file".into()
  } else if code == IN_USE {
    "Another program has the file open".into()
  } else if NO_CODEC.contains(&code) {
    "Windows has no codec for this".into()
  } else {
    let said = e.message();
    if said.is_empty() {
      format!("Windows says 0x{code:08X}")
    } else {
      said
    }
  }
}
