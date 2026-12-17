//! Row math for wrapped views (list, tiles, icon grids): items are laid out in lines of
//! `cols` cells, and group headers break the flow with a full-width line of their own.
use crate::group::Row;
use std::ops::Range;

/// One line of a wrapped view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// `rows[i]` is a header.
    Header(usize),
    /// `rows[range]` are items shown side by side.
    Items(Range<usize>),
}

/// How many cells of `cell_w` (with `gap` between them) fit in `avail` pixels; at least 1.
pub fn columns(avail: f32, cell_w: f32, gap: f32) -> usize {
    if !(avail.is_finite() && cell_w > 0.0) {
        return 1;
    }
    // n cells need n*cell + (n-1)*gap  <=  avail
    (((avail + gap) / (cell_w + gap)).floor() as usize).max(1)
}

/// Lines for ungrouped `n` items in `cols` columns.
pub fn flat_line_count(n: usize, cols: usize) -> usize {
    n.div_ceil(cols.max(1))
}

/// Item positions shown on line `line` (ungrouped).
pub fn flat_line_items(line: usize, n: usize, cols: usize) -> Range<usize> {
    let cols = cols.max(1);
    let start = line.saturating_mul(cols).min(n);
    start..(start + cols).min(n)
}

/// Wrap grouped rows into lines of at most `cols` items; headers get their own line.
pub fn pack(rows: &[Row], cols: usize) -> Vec<Line> {
    let cols = cols.max(1);
    let mut out = Vec::with_capacity(rows.len() / cols + 8);
    let mut start: Option<usize> = None;
    for (i, r) in rows.iter().enumerate() {
        match r {
            Row::Header { .. } => {
                if let Some(s) = start.take() {
                    out.push(Line::Items(s..i));
                }
                out.push(Line::Header(i));
            }
            Row::Item(_) => {
                let s = *start.get_or_insert(i);
                if i + 1 - s == cols {
                    out.push(Line::Items(s..i + 1));
                    start = None;
                }
            }
        }
    }
    if let Some(s) = start {
        out.push(Line::Items(s..rows.len()));
    }
    out
}

/// Line that shows `rows[row]` (header or item).
pub fn line_of_row(lines: &[Line], row: usize) -> Option<usize> {
    // Lines cover rows in increasing order: binary search on the first row of each line.
    let first = |l: &Line| match l {
        Line::Header(i) => *i,
        Line::Items(r) => r.start,
    };
    let i = lines.partition_point(|l| first(l) <= row).checked_sub(1)?;
    match &lines[i] {
        Line::Header(h) => (*h == row).then_some(i),
        Line::Items(r) => r.contains(&row).then_some(i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h() -> Row {
        Row::Header { label: "x".into(), count: 0, collapsed: false }
    }

    #[test]
    fn columns_fit_and_never_zero() {
        assert_eq!(columns(1000.0, 100.0, 0.0), 10);
        assert_eq!(columns(1000.0, 100.0, 10.0), 9); // 9*100 + 8*10 = 980
        assert_eq!(columns(1089.0, 100.0, 10.0), 9);
        assert_eq!(columns(1090.0, 100.0, 10.0), 10); // 10*100 + 9*10 = 1090
        assert_eq!(columns(50.0, 100.0, 10.0), 1);
        assert_eq!(columns(0.0, 100.0, 10.0), 1);
        assert_eq!(columns(f32::NAN, 100.0, 10.0), 1);
        assert_eq!(columns(500.0, 0.0, 0.0), 1);
    }

    #[test]
    fn flat_lines() {
        assert_eq!(flat_line_count(0, 4), 0);
        assert_eq!(flat_line_count(8, 4), 2);
        assert_eq!(flat_line_count(9, 4), 3);
        assert_eq!(flat_line_count(9, 0), 9, "0 columns behaves like 1");
        assert_eq!(flat_line_items(0, 9, 4), 0..4);
        assert_eq!(flat_line_items(2, 9, 4), 8..9);
        assert_eq!(flat_line_items(5, 9, 4), 9..9, "past the end is empty");
        // 100k items stay O(1)
        assert_eq!(flat_line_items(24_999, 100_000, 4), 99_996..100_000);
    }

    #[test]
    fn pack_breaks_at_headers() {
        let rows = vec![h(), Row::Item(0), Row::Item(1), Row::Item(2), h(), Row::Item(3)];
        assert_eq!(
            pack(&rows, 2),
            vec![Line::Header(0), Line::Items(1..3), Line::Items(3..4), Line::Header(4), Line::Items(5..6)]
        );
        // collapsed group: header directly followed by header
        let rows = vec![h(), h(), Row::Item(0)];
        assert_eq!(pack(&rows, 3), vec![Line::Header(0), Line::Header(1), Line::Items(2..3)]);
        assert_eq!(pack(&[], 3), vec![]);
        assert_eq!(pack(&[Row::Item(0), Row::Item(1)], 0), vec![Line::Items(0..1), Line::Items(1..2)]);
    }

    #[test]
    fn finds_line_of_a_row() {
        let rows = vec![h(), Row::Item(0), Row::Item(1), Row::Item(2), h(), Row::Item(3)];
        let lines = pack(&rows, 2);
        assert_eq!(line_of_row(&lines, 0), Some(0));
        assert_eq!(line_of_row(&lines, 2), Some(1));
        assert_eq!(line_of_row(&lines, 3), Some(2));
        assert_eq!(line_of_row(&lines, 5), Some(4));
        assert_eq!(line_of_row(&lines, 6), None);
    }
}
