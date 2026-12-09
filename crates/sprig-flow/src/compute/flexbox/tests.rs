use super::{FlexLine, Lines, relifetime};

/// The lines' pool hands back the buffer it was given, so a steady frame's flex layout doesn't allocate.
#[test]
fn lines_keep_their_buffer() {
    let mut lines = Lines::take();
    let mut items = [];
    lines.reserve(8);
    lines.push(FlexLine {
        items: &mut items,
        cross_size: 0.0,
        offset_cross: 0.0,
    });
    let ptr = lines.as_ptr() as usize;
    let reused = relifetime(std::mem::take(&mut lines.0));
    assert_eq!((reused.as_ptr() as usize, reused.len()), (ptr, 0));
    assert!(reused.capacity() >= 8);
    lines.0 = reused;
    drop(lines);
    assert_eq!(Lines::take().as_ptr() as usize, ptr);
}
