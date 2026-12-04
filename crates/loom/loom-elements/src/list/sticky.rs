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

#[cfg(test)]
mod tests {
    use super::sticky_header;
    use crate::list::RowHeights;

    #[test]
    fn the_next_header_pushes_the_pinned_one_away() {
        let rows = RowHeights::new(vec![20., 50., 50., 20., 50.]);
        let headers = [0, 3];
        assert_eq!(sticky_header(&rows, &headers, 0.), Some((0, 0.)));
        assert_eq!(sticky_header(&rows, &headers, 90.), Some((0, 0.)));
        assert_eq!(sticky_header(&rows, &headers, 110.), Some((0, -10.)));
        assert_eq!(sticky_header(&rows, &headers, 130.), Some((3, 0.)));
        assert_eq!(sticky_header(&rows, &[2], 10.), None);
    }
}
