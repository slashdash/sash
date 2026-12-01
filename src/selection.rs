// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! Mouse selection over the terminal grid: drag, word, line, and copy text.

use crate::term::Grid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPos {
    pub x: u16,
    /// Absolute content row: `grid.offset` plus the viewport row. Naming content
    /// instead of viewport rows keeps a selection on its text when output shifts
    /// the viewport.
    pub y: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cells,
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: CellPos,
    pub head: CellPos,
    pub kind: Kind,
}

impl Selection {
    pub fn new(anchor: CellPos, kind: Kind) -> Self {
        Self {
            anchor,
            head: anchor,
            kind,
        }
    }

    pub fn extend(&mut self, head: CellPos) {
        self.head = head;
    }

    /// The selection's flat inclusive cell range: `(first, last)` row-major
    /// indices into the grid's viewport. `None` when the grid has no cells or the
    /// selection has scrolled completely out of the viewport. Callers that test
    /// many cells should resolve this once, not call [`Self::contains`] per cell.
    pub fn range(&self, grid: &Grid) -> Option<(usize, usize)> {
        if grid.cols == 0 || grid.rows == 0 {
            return None;
        }
        let cols = grid.cols as u64;
        let key = |p: CellPos| p.y as u64 * cols + p.x as u64;
        let anchor = clamp(grid, self.anchor);
        let head = clamp(grid, self.head);
        let (lo, hi) = match self.kind {
            Kind::Cells => {
                let a = key(anchor);
                let h = key(head);
                (a.min(h), a.max(h))
            }
            Kind::Word => {
                let (a_start, a_end) = word_bounds(grid, anchor);
                let (h_start, h_end) = word_bounds(grid, head);
                let starts = [key(a_start), key(h_start)];
                let ends = [key(a_end), key(h_end)];
                (
                    *starts.iter().min().unwrap_or(&0),
                    *ends.iter().max().unwrap_or(&0),
                )
            }
            Kind::Line => {
                let y0 = anchor.y.min(head.y) as u64;
                let y1 = anchor.y.max(head.y) as u64;
                (y0 * cols, (y1 + 1) * cols - 1)
            }
        };
        // The endpoints are absolute content rows; clip them to the rows this
        // snapshot still holds. A selection that scrolled partly away then copies
        // its visible part instead of whatever moved into its old viewport rows.
        let first = grid.offset.saturating_mul(cols);
        let last = grid
            .offset
            .saturating_add(grid.rows as u64)
            .saturating_mul(cols)
            .saturating_sub(1);
        let (mut lo, mut hi) = (lo.max(first), hi.min(last));
        if lo > hi {
            return None;
        }
        // A cell drag selects whole glyphs: if an endpoint lands on a wide
        // glyph's spacer, pull it onto the lead (and the lead's spacer on the
        // other end), so the highlight and the copied text agree.
        if self.kind == Kind::Cells {
            let cell = |key: u64| grid.cells.get((key - first) as usize);
            if lo > first && cell(lo - 1).is_some_and(|cell| cell.wide) {
                lo -= 1;
            }
            if cell(hi).is_some_and(|cell| cell.wide) && hi < last {
                hi += 1;
            }
        }
        Some(((lo - first) as usize, (hi - first) as usize))
    }

    pub fn contains(&self, grid: &Grid, x: u16, y: u16) -> bool {
        if x >= grid.cols || y >= grid.rows {
            return false;
        }
        let Some((lo, hi)) = self.range(grid) else {
            return false;
        };
        let key = y as usize * grid.cols as usize + x as usize;
        key >= lo && key <= hi
    }

    /// A click that has not been dragged anywhere.
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn text(&self, grid: &Grid) -> String {
        let Some((lo, hi)) = self.range(grid) else {
            return String::new();
        };
        let cols = grid.cols as usize;
        let y0 = lo / cols;
        let y1 = hi / cols;
        let mut lines: Vec<String> = Vec::new();
        for y in y0..=y1 {
            let mut line = String::new();
            for x in 0..grid.cols {
                let key = y * cols + x as usize;
                if key >= lo
                    && key <= hi
                    && let Some(cell) = grid.cell(x, y as u16)
                {
                    line.push_str(&cell.text);
                }
            }
            lines.push(line.trim_end_matches([' ', '\t']).to_string());
        }
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
}

pub fn word_at(grid: &Grid, at: CellPos) -> Selection {
    let at = clamp(grid, at);
    let (start, end) = word_bounds(grid, at);
    Selection {
        anchor: start,
        head: end,
        kind: Kind::Word,
    }
}

pub fn line_at(grid: &Grid, at: CellPos) -> Selection {
    let at = clamp(grid, at);
    let end = grid.cols.saturating_sub(1);
    Selection {
        anchor: CellPos { x: 0, y: at.y },
        head: CellPos { x: end, y: at.y },
        kind: Kind::Line,
    }
}

/// Clamp the column. The row stays absolute: clamping it to the viewport would
/// silently point the selection at different text.
fn clamp(grid: &Grid, p: CellPos) -> CellPos {
    CellPos {
        x: p.x.min(grid.cols.saturating_sub(1)),
        y: p.y,
    }
}

fn is_word_cell(grid: &Grid, x: u16, y: u16) -> bool {
    let Some(cell) = grid.cell(x, y) else {
        return false;
    };
    if cell.wide_tail {
        // The empty spacer of a wide glyph belongs to the glyph's word, so a run
        // of wide characters is one word instead of characters split by spacers.
        return x > 0 && is_word_cell(grid, x - 1, y);
    }
    !cell.text.is_empty() && !cell.text.chars().all(char::is_whitespace)
}

/// Inclusive bounds of the non-space run containing the cell, or the cell
/// itself when it is blank or whitespace.
fn word_bounds(grid: &Grid, at: CellPos) -> (CellPos, CellPos) {
    let at = clamp(grid, at);
    let Some(y) = grid.viewport_y(at.y) else {
        // Scrolled off: the snapshot no longer holds this row, so stay on the cell
        // rather than reading whatever now sits at the same viewport row.
        return (at, at);
    };
    if grid.cols == 0 || !is_word_cell(grid, at.x, y) {
        return (at, at);
    }
    let mut start = at.x;
    while start > 0 && is_word_cell(grid, start - 1, y) {
        start -= 1;
    }
    let mut end = at.x;
    while end + 1 < grid.cols && is_word_cell(grid, end + 1, y) {
        end += 1;
    }
    (CellPos { x: start, y: at.y }, CellPos { x: end, y: at.y })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::{Cell, Grid};

    /// A non-ASCII character stands for a wide grapheme: its lead cell holds the
    /// character and the next cell is the empty spacer libghostty emits.
    fn grid(rows: &[&str]) -> Grid {
        grid_at(0, rows)
    }

    fn grid_at(offset: u64, rows: &[&str]) -> Grid {
        let width = |row: &&str| {
            row.chars()
                .map(|ch| if ch.is_ascii() { 1 } else { 2 })
                .sum::<usize>()
        };
        let cols = rows.iter().map(width).max().unwrap_or(0);
        let mut cells = Vec::with_capacity(cols * rows.len());
        for row in rows {
            let mut built: Vec<Cell> = Vec::with_capacity(cols);
            for ch in row.chars() {
                if ch.is_ascii() {
                    let mut cell = Cell::default();
                    cell.text.push(ch);
                    built.push(cell);
                } else {
                    let mut lead = Cell::default();
                    lead.text.push(ch);
                    lead.wide = true;
                    built.push(lead);
                    built.push(Cell {
                        wide_tail: true,
                        ..Cell::default()
                    });
                }
            }
            built.resize_with(cols, Cell::default);
            cells.extend(built);
        }
        Grid {
            cols: cols as u16,
            rows: rows.len() as u16,
            offset,
            cells,
            ..Grid::default()
        }
    }

    fn pos(x: u16, y: u32) -> CellPos {
        CellPos { x, y }
    }

    #[test]
    fn drag_forward_is_a_linear_range() {
        let grid = grid(&["abc def", "  x  ", ""]);
        let mut selection = Selection::new(pos(5, 0), Kind::Cells);
        selection.extend(pos(2, 1));
        assert!(!selection.contains(&grid, 4, 0));
        assert!(selection.contains(&grid, 5, 0));
        assert!(selection.contains(&grid, 6, 0));
        assert!(selection.contains(&grid, 0, 1));
        assert!(selection.contains(&grid, 2, 1));
        assert!(!selection.contains(&grid, 3, 1));
        assert_eq!(selection.text(&grid), "ef\n  x");
    }

    #[test]
    fn drag_backward_is_the_same_range() {
        let grid = grid(&["abc def", "  x  ", ""]);
        let mut selection = Selection::new(pos(2, 1), Kind::Cells);
        selection.extend(pos(5, 0));
        assert!(!selection.contains(&grid, 4, 0));
        assert!(selection.contains(&grid, 0, 1));
        assert!(!selection.contains(&grid, 3, 1));
        assert_eq!(selection.text(&grid), "ef\n  x");
    }

    #[test]
    fn word_at_selects_a_whole_url() {
        let grid = grid(&["see https://a.b/c now"]);
        let selection = word_at(&grid, pos(10, 0));
        assert_eq!(selection.anchor, pos(4, 0));
        assert_eq!(selection.head, pos(16, 0));
        assert_eq!(selection.text(&grid), "https://a.b/c");
        assert!(selection.contains(&grid, 4, 0));
        assert!(selection.contains(&grid, 16, 0));
        assert!(!selection.contains(&grid, 17, 0));
        assert!(!selection.contains(&grid, 3, 0));
    }

    #[test]
    fn line_at_selects_the_whole_row() {
        let grid = grid(&["abc def", "  x  ", ""]);
        let selection = line_at(&grid, pos(4, 1));
        assert_eq!(selection.anchor, pos(0, 1));
        assert_eq!(selection.head, pos(6, 1));
        assert!(selection.contains(&grid, 0, 1));
        assert!(selection.contains(&grid, 6, 1));
        assert!(!selection.contains(&grid, 0, 0));
        assert_eq!(selection.text(&grid), "  x");
    }

    #[test]
    fn text_trims_trailing_spaces_and_blank_lines() {
        let grid = grid(&["abc def", "  x  ", ""]);
        let mut selection = Selection::new(pos(0, 0), Kind::Cells);
        selection.extend(pos(6, 2));
        assert_eq!(selection.text(&grid), "abc def\n  x");
    }

    #[test]
    fn text_keeps_internal_blank_lines() {
        let grid = grid(&["a", "", "b"]);
        let mut selection = Selection::new(pos(0, 0), Kind::Cells);
        selection.extend(pos(0, 2));
        assert_eq!(selection.text(&grid), "a\n\nb");
    }

    #[test]
    fn blank_anchor_selects_only_that_cell() {
        let grid = grid(&["abc def", "  x  ", ""]);
        let selection = word_at(&grid, pos(6, 1));
        assert_eq!(selection.anchor, pos(6, 1));
        assert_eq!(selection.head, pos(6, 1));
        assert!(selection.is_empty());
        assert!(selection.contains(&grid, 6, 1));
        assert!(!selection.contains(&grid, 5, 1));
        assert_eq!(selection.text(&grid), "");
    }

    #[test]
    fn range_is_the_flat_inclusive_cell_range() {
        let grid = grid(&["abc def", "  x  ", "y"]);
        let cols = grid.cols as usize;
        let mut cells = Selection::new(pos(5, 0), Kind::Cells);
        cells.extend(pos(2, 1));
        assert_eq!(cells.range(&grid), Some((5, cols + 2)));

        let word = word_at(&grid, pos(5, 0));
        assert_eq!(word.range(&grid), Some((4, 6)));

        let line = line_at(&grid, pos(4, 1));
        assert_eq!(line.range(&grid), Some((cols, 2 * cols - 1)));

        let empty = Grid::default();
        assert_eq!(Selection::new(pos(0, 0), Kind::Cells).range(&empty), None);
    }

    #[test]
    fn positions_are_clamped_to_the_grid() {
        let grid = grid(&["ab", "cd"]);
        let mut selection = Selection::new(pos(0, 0), Kind::Cells);
        selection.extend(pos(99, 99));
        assert_eq!(selection.text(&grid), "ab\ncd");
        assert!(!selection.contains(&grid, 2, 0));
    }

    #[test]
    fn selection_is_anchored_to_content_not_viewport_rows() {
        // c5..c10 sit at viewport rows 0..5.
        let before = grid_at(5, &["c5", "c6", "c7", "c8", "c9", "c10"]);
        let mut selection = Selection::new(pos(0, 8), Kind::Cells);
        selection.extend(pos(1, 9));
        assert_eq!(selection.text(&before), "c8\nc9");

        // Three lines arrive: the same content sits three rows higher and the
        // viewport offset grew by three.
        let after = grid_at(8, &["c8", "c9", "c10", "c11", "c12", "c13"]);
        assert_eq!(selection.text(&after), "c8\nc9");
        // The rows the selection used to occupy now hold later output.
        assert!(!selection.contains(&after, 0, 3));
        assert!(!selection.contains(&after, 1, 4));

        // A selection whose first rows scrolled away copies only its visible part,
        // not whatever moved into its old viewport rows.
        let mut tall = Selection::new(pos(0, 6), Kind::Cells);
        tall.extend(pos(1, 8));
        assert_eq!(tall.text(&before), "c6\nc7\nc8");
        assert_eq!(tall.text(&after), "c8");
        assert!(!tall.contains(&after, 0, 1));
        assert!(tall.contains(&after, 0, 0));

        // A selection fully above the viewport copies nothing.
        let mut gone = Selection::new(pos(0, 5), Kind::Cells);
        gone.extend(pos(2, 6));
        assert_eq!(gone.text(&after), "");
        assert_eq!(gone.range(&after), None);
    }

    #[test]
    fn wide_glyphs_select_as_one_word() {
        let run = grid(&["あああ", "abc"]);
        let word = word_at(&run, pos(0, 0));
        assert_eq!(word.anchor, pos(0, 0));
        assert_eq!(word.head, pos(5, 0));
        assert_eq!(word.text(&run), "あああ");
        // The empty spacers between the leads belong to the word.
        assert!(word.contains(&run, 1, 0));
        assert!(word.contains(&run, 3, 0));

        // Double-clicking a spacer resolves to the same run.
        let from_spacer = word_at(&run, pos(1, 0));
        assert_eq!(from_spacer.anchor, pos(0, 0));
        assert_eq!(from_spacer.head, pos(5, 0));

        // A line selection includes the whole run.
        let line = line_at(&run, pos(2, 0));
        assert_eq!(line.anchor, pos(0, 0));
        assert_eq!(line.head, pos(5, 0));
        assert!(line.contains(&run, 5, 0));
        assert_eq!(line.text(&run), "あああ");

        // A blank cell between wide runs is still a break.
        let spaced = grid(&["あ あ"]);
        let first = word_at(&spaced, pos(1, 0));
        assert_eq!((first.anchor, first.head), (pos(0, 0), pos(1, 0)));
        let second = word_at(&spaced, pos(4, 0));
        assert_eq!((second.anchor, second.head), (pos(3, 0), pos(4, 0)));
    }

    #[test]
    fn a_drag_across_wide_glyphs_selects_whole_glyphs() {
        let grid = grid(&["ああ"]);
        // Spacer of the first glyph to the lead of the second.
        let mut drag = Selection::new(pos(1, 0), Kind::Cells);
        drag.extend(pos(2, 0));
        assert_eq!(drag.range(&grid), Some((0, 3)));
        assert_eq!(drag.text(&grid), "ああ");

        // A click on either half of one glyph selects that glyph whole.
        for x in [0, 1] {
            let mut one = Selection::new(pos(x, 0), Kind::Cells);
            one.extend(pos(x, 0));
            assert_eq!(one.range(&grid), Some((0, 1)), "x={x}");
            assert_eq!(one.text(&grid), "あ");
        }
    }

    #[test]
    fn ascii_words_are_unchanged() {
        let grid = grid(&["foo  bar"]);
        let word = word_at(&grid, pos(1, 0));
        assert_eq!((word.anchor, word.head), (pos(0, 0), pos(2, 0)));
        assert_eq!(word.text(&grid), "foo");
        let blank = word_at(&grid, pos(3, 0));
        assert!(blank.is_empty(), "a blank cell stays a break");
        assert_eq!(blank.text(&grid), "");
        assert_eq!(word_at(&grid, pos(6, 0)).anchor, pos(5, 0));
    }
}
