use super::RowHeights;

/// The section header pinned to the top at `offset` and where it is drawn: the header of the
/// section in view, pushed up as the next section's header arrives. `headers` are row indexes,
/// in order.
#[must_use]
pub fn sticky_header(rows: &RowHeights, headers: &[usize], offset: f32) -> Option<(usize, f32)> {
    let at = headers.partition_point(|h| rows.offset_of(*h) <= offset);
    let current = *headers.get(at.checked_sub(1)?)?;
    let height = rows.height_of(current);
    let y = headers
        .get(at)
        .map_or(0., |next| (rows.offset_of(*next) - offset - height).min(0.));
    Some((current, y))
}
