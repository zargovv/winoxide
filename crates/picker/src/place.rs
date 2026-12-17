//! Where the card is: under the pointer, or above it where there is no room.

/// From the pixel pointed at to the card, so that neither hides the other.
const GAP: f32 = 24.0;
/// To the screen's edges.
const EDGE: f32 = 8.0;

/// The card is below the pointer.
pub fn is_below(pointer: f32, tall: f32, screen: f32) -> bool {
  pointer + GAP + tall + EDGE <= screen || pointer < screen / 2.0
}

/// Its left and upper edge. `below` goes from 0 (above) to 1.
pub fn corner(
  pointer: (f32, f32),
  (wide, tall): (f32, f32),
  screen: (f32, f32),
  below: f32,
) -> (f32, f32) {
  let within = |v: f32, long: f32, room: f32| v.min(room - long - EDGE).max(EDGE);
  let above = pointer.1 - GAP - tall;
  let under = pointer.1 + GAP;
  (
    within(pointer.0 - wide / 2.0, wide, screen.0),
    within(above + (under - above) * below, tall, screen.1),
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  const SCREEN: (f32, f32) = (1000.0, 800.0);
  const CARD: (f32, f32) = (200.0, 240.0);

  fn at(pointer: (f32, f32)) -> (f32, f32) {
    let below = is_below(pointer.1, CARD.1, SCREEN.1);
    corner(pointer, CARD, SCREEN, if below { 1.0 } else { 0.0 })
  }

  #[test]
  fn it_is_under_the_pointer_where_there_is_room() {
    assert_eq!(at((500.0, 100.0)), (400.0, 124.0));
    assert_eq!(at((500.0, 700.0)), (400.0, 436.0), "above");
  }

  #[test]
  fn it_stays_on_the_screen_and_off_the_pointer() {
    for x in (0..=1000).step_by(50) {
      for y in (0..=800).step_by(20) {
        let pointer = (x as f32, y as f32);
        let (left, top) = at(pointer);
        assert!(left >= EDGE && left + CARD.0 <= SCREEN.0 - EDGE);
        assert!(top >= EDGE && top + CARD.1 <= SCREEN.1 - EDGE);
        assert!(top > pointer.1 || top + CARD.1 < pointer.1, "{pointer:?}");
      }
    }
  }
}
