//! Display-only Unicode Bidi layout for terminal rows.
//!
//! Mirrors `TerminalTextLayout.java` so visual cell ordering, wide characters,
//! combining marks (such as Arabic harakat), bitmap tile anchoring, and touch
//! selection handles behave identically between the GPU and Canvas renderers.

use unicode_bidi::{bidi_class, BidiClass, BidiInfo, Level};

use termux_core::screen::text_style;
use termux_core::wcwidth;

use crate::types::{BidiCell, BidiRun};

/// Display-only bidi mapping for a single terminal row.
#[derive(Debug, Clone)]
pub struct BidiLayout {
    runs: Vec<BidiRun>,
    logical_cells: Vec<BidiCell>,
    visual_to_logical: Vec<usize>,
}

/// Whether `text` has characters that are displayed right to left. Like
/// `java.text.Bidi.requiresBidi`, but it also finds scripts outside of the basic
/// plane, such as Adlam, and right-to-left isolates.
#[inline]
pub fn requires_bidi(text: &[char]) -> bool {
    text.iter().any(|&c| {
        // Finding the class takes a search, which most text can skip.
        (matches!(c, '\u{0590}'..='\u{2069}') || c >= '\u{FB1D}')
            && matches!(
                bidi_class(c),
                BidiClass::R
                    | BidiClass::AL
                    | BidiClass::AN
                    | BidiClass::RLE
                    | BidiClass::RLO
                    | BidiClass::RLI
            )
    })
}

impl BidiLayout {
    /// Computes a display-only Bidi layout for `text` / `styles` across
    /// `columns`, or returns `None` when the row is pure LTR and can use the
    /// zero-allocation fast path.
    pub fn compute(text: &[char], styles: &[u64], columns: usize) -> Option<Self> {
        if columns == 0 || !requires_bidi(text) {
            return None;
        }

        let mut cells: Vec<BidiCell> = Vec::with_capacity(columns);
        let mut logical_cells: Vec<BidiCell> = vec![
            BidiCell {
                column: 0,
                width: 1,
                start: text.len(),
                end: text.len(),
                bitmap: false,
                level: 0,
                visual_column: 0,
            };
            columns
        ];

        let space_used = text.len();
        let mut column = 0usize;
        let mut index = 0usize;
        while column < columns && index < space_used {
            let start = index;
            let c = text[index];
            let width = wcwidth::width(c).clamp(1, columns - column);
            index += 1;
            while index < space_used && wcwidth::width(text[index]) == 0 {
                index += 1;
            }
            let style = styles.get(column).copied().unwrap_or(0);
            let cell = BidiCell {
                column,
                width,
                start,
                end: index,
                bitmap: text_style::is_terminal_bitmap(style),
                level: 0,
                visual_column: column,
            };
            cells.push(cell);
            column += width;
        }
        while column < columns {
            cells.push(BidiCell {
                column,
                width: 1,
                start: space_used,
                end: space_used,
                bitmap: false,
                level: 0,
                visual_column: column,
            });
            column += 1;
        }

        // Resolve UAX #9 bidi segments between fixed bitmap tiles separately,
        // keeping the terminal grid and prompt left-anchored (LTR paragraph).
        let mut logical = cells;
        let mut visual_indices: Vec<usize> = (0..logical.len()).collect();

        let mut seg_start = 0usize;
        while seg_start < logical.len() {
            if logical[seg_start].bitmap || logical[seg_start].start >= logical[seg_start].end {
                seg_start += 1;
                continue;
            }
            let mut seg_end = seg_start + 1;
            while seg_end < logical.len()
                && !logical[seg_end].bitmap
                && logical[seg_end].start < logical[seg_end].end
            {
                seg_end += 1;
            }

            let mut seg_str = String::new();
            let mut cell_byte_offsets = Vec::with_capacity(seg_end - seg_start);
            for cell in &logical[seg_start..seg_end] {
                cell_byte_offsets.push(seg_str.len());
                for &ch in &text[cell.start..cell.end] {
                    seg_str.push(ch);
                }
            }

            let bidi_info = BidiInfo::new(&seg_str, Some(Level::ltr()));
            // Spaces at the end of a line get the direction of the paragraph (rule L1),
            // which `BidiInfo::levels` does not include.
            let line_levels: Vec<Level> = bidi_info
                .paragraphs
                .iter()
                .flat_map(|paragraph| {
                    let range = paragraph.range.clone();
                    bidi_info.reordered_levels(paragraph, range.clone())[range].to_vec()
                })
                .collect();
            let mut levels = Vec::with_capacity(seg_end - seg_start);
            for (rel, &byte_off) in cell_byte_offsets.iter().enumerate() {
                let lvl = line_levels.get(byte_off).map(|l| l.number()).unwrap_or(0);
                logical[seg_start + rel].level = lvl;
                levels.push(lvl);
            }

            reorder_visually(&levels, &mut visual_indices[seg_start..seg_end]);
            seg_start = seg_end;
        }

        // Assign visual columns and fill visual_to_logical + logical_cells maps.
        let mut visual_to_logical = vec![0usize; columns];
        let mut visual_col = 0usize;
        for &cell_idx in &visual_indices {
            let cell = &mut logical[cell_idx];
            cell.visual_column = visual_col;
            let cell_copy = *cell;
            for x in 0..cell_copy.width {
                if visual_col + x < columns {
                    visual_to_logical[visual_col + x] = cell_copy.column + x;
                }
                if cell_copy.column + x < columns {
                    logical_cells[cell_copy.column + x] = cell_copy;
                }
            }
            visual_col += cell_copy.width;
        }

        // Group contiguous logical cells with matching (level, bitmap, non-empty)
        // into directional BidiRuns.
        let mut runs = Vec::new();
        let mut run_start = 0usize;
        while run_start < logical.len() {
            let first = logical[run_start];
            let first_non_empty = first.start < first.end;
            let mut run_end = run_start + 1;
            while run_end < logical.len() {
                let next = logical[run_end];
                if next.level == first.level
                    && next.bitmap == first.bitmap
                    && (next.start < next.end) == first_non_empty
                {
                    run_end += 1;
                } else {
                    break;
                }
            }
            runs.push(BidiRun {
                cells: logical[run_start..run_end].to_vec(),
            });
            run_start = run_end;
        }

        Some(Self {
            runs,
            logical_cells,
            visual_to_logical,
        })
    }

    pub fn runs(&self) -> &[BidiRun] {
        &self.runs
    }

    pub fn logical_column(&self, visual_column: usize) -> usize {
        if self.visual_to_logical.is_empty() {
            return 0;
        }
        self.visual_to_logical[visual_column.min(self.visual_to_logical.len() - 1)]
    }

    pub fn visual_column(&self, logical_column: usize) -> usize {
        if self.logical_cells.is_empty() {
            return 0;
        }
        self.logical_cells[logical_column.min(self.logical_cells.len() - 1)].visual_column
    }

    /// Leading/trailing visual edge of a logical selection endpoint, including
    /// wide cells and RTL reversals (matches `TerminalTextLayout.selectionEdge`).
    pub fn selection_edge(&self, column: usize, end: bool) -> usize {
        if self.logical_cells.is_empty() {
            return 0;
        }
        let cell = self.logical_cells[column.min(self.logical_cells.len() - 1)];
        cell.visual_column + if end != cell.is_rtl() { cell.width } else { 0 }
    }

    pub fn is_rtl_at(&self, column: usize) -> bool {
        if self.logical_cells.is_empty() {
            return false;
        }
        self.logical_cells[column.min(self.logical_cells.len() - 1)].is_rtl()
    }

    pub fn selection_column(&self, visual_edge: f32, end: bool, previous: usize) -> usize {
        if self.logical_cells.is_empty() {
            return 0;
        }
        let mut result = previous.min(self.logical_cells.len() - 1);
        let mut distance = (self.selection_edge(result, end) as f32 - visual_edge).abs();
        for run in &self.runs {
            for cell in &run.cells {
                let candidate = (self.selection_edge(cell.column, end) as f32 - visual_edge).abs();
                if candidate < distance {
                    distance = candidate;
                    result = cell.column;
                }
            }
        }
        result
    }
}

/// UAX #9 Rule L2 visual reordering matching `java.text.Bidi.reorderVisually`.
fn reorder_visually(levels: &[u8], indices: &mut [usize]) {
    let mut max_level = 0u8;
    let mut min_odd = u8::MAX;
    for &lvl in levels {
        if lvl > max_level {
            max_level = lvl;
        }
        if (lvl & 1) != 0 && lvl < min_odd {
            min_odd = lvl;
        }
    }
    if min_odd == u8::MAX {
        return;
    }

    // Keep track of per-slot levels alongside indices as sub-slices reverse.
    let mut cur_levels = levels.to_vec();
    let mut level = max_level;
    while level >= min_odd {
        let mut i = 0;
        while i < cur_levels.len() {
            if cur_levels[i] >= level {
                let start = i;
                while i < cur_levels.len() && cur_levels[i] >= level {
                    i += 1;
                }
                indices[start..i].reverse();
                cur_levels[start..i].reverse();
            } else {
                i += 1;
            }
        }
        if level == 0 {
            break;
        }
        level -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termux_core::screen::TerminalRow;

    fn make_row(text: &str, columns: usize, styles: Option<&[u64]>) -> (Vec<char>, Vec<u64>) {
        let mut row = TerminalRow::new(columns, text_style::NORMAL);
        let mut col = 0usize;
        for c in text.chars() {
            let w = wcwidth::width(c);
            if w == 0 {
                if col > 0 {
                    row.set_char(col - 1, c, text_style::NORMAL);
                }
            } else if col + w <= columns {
                row.set_char(col, c, text_style::NORMAL);
                col += w;
            }
        }
        let mut out_styles = row.styles().to_vec();
        if let Some(custom) = styles {
            for (i, &s) in custom.iter().enumerate().take(columns) {
                out_styles[i] = s;
            }
        }
        (row.text().to_vec(), out_styles)
    }

    fn find_start_of_col(text: &[char], target_col: usize) -> usize {
        let mut col = 0usize;
        let mut i = 0usize;
        while i < text.len() {
            let w = wcwidth::width(text[i]);
            if w > 0 {
                if col == target_col || col + w > target_col {
                    return i;
                }
                col += w;
            }
            i += 1;
        }
        text.len()
    }

    #[test]
    fn arabic_cells_reverse_but_marks_and_stored_text_stay_logical() {
        let (text, styles) = make_row("سَلَام", 8, None);
        let layout = BidiLayout::compute(&text, &styles, 8).expect("arabic requires bidi");
        for i in 0..4 {
            assert_eq!(3 - i, layout.logical_column(i));
            assert_eq!(3 - i, layout.visual_column(i));
            assert_eq!(4 - i, layout.selection_edge(i, false));
            assert_eq!(3 - i, layout.selection_edge(i, true));
            assert_eq!(i, layout.selection_column((4 - i) as f32, false, i));
            assert_eq!(i, layout.selection_column((3 - i) as f32, true, i));
        }
        assert_eq!(4, layout.visual_column(4));
        let first = layout.runs()[0].cells[0];
        let cluster: String = text[first.start..first.end].iter().collect();
        assert_eq!("سَ", cluster);
    }

    #[test]
    fn mixed_directions_keep_prompt_digits_and_url_readable() {
        let (text, styles) = make_row("$ سلام 123 https://a.b", 30, None);
        let layout = BidiLayout::compute(&text, &styles, 30).expect("mixed bidi");
        let mut visual = String::new();
        for i in 0..30 {
            let idx = find_start_of_col(&text, layout.logical_column(i));
            visual.push(text[idx]);
        }
        assert_eq!("$ 123 مالس https://a.b", visual.trim());
        for i in 0..30 {
            assert_eq!(i, layout.logical_column(layout.visual_column(i)));
        }
    }

    #[test]
    fn wide_and_supplementary_characters_remain_whole() {
        let (text, styles) = make_row("😀 سَلام 界", 15, None);
        let layout = BidiLayout::compute(&text, &styles, 15).expect("emoji + arabic");
        assert_eq!(0, layout.logical_column(0));
        assert_eq!(1, layout.logical_column(1));
        assert_eq!(6, layout.logical_column(3));
        assert_eq!(3, layout.logical_column(6));
        assert_eq!(2, layout.selection_edge(1, true));
        assert_eq!(10, layout.selection_edge(8, true));
    }

    #[test]
    fn ltr_rows_keep_fast_path_and_bitmap_coordinates_stay_fixed() {
        let (ltr_text, ltr_styles) = make_row("ascii 界 😀", 20, None);
        assert!(BidiLayout::compute(&ltr_text, &ltr_styles, 20).is_none());

        let mut custom = vec![text_style::NORMAL; 12];
        custom[4] = text_style::encode_terminal_bitmap(0, 0, 0);
        let (text, styles) = make_row("سلام سلام", 12, Some(&custom));
        let layout = BidiLayout::compute(&text, &styles, 12).expect("arabic around bitmap");
        assert_eq!(4, layout.logical_column(4));
        assert_eq!(3, layout.logical_column(0));
        assert_eq!(0, layout.logical_column(3));
        assert_eq!(8, layout.logical_column(5));
        assert_eq!(5, layout.logical_column(8));
    }

    #[test]
    fn handles_wide_char_at_trailing_edge_and_short_rows_safely() {
        let chars: Vec<char> = "سلا界".chars().collect();
        let styles = vec![text_style::NORMAL; 4];
        let layout = BidiLayout::compute(&chars, &styles, 4).expect("trailing wide char");
        assert!(layout.logical_column(3) < 4);
    }

    #[test]
    fn spaces_at_the_end_of_a_line_stay_left_to_right() {
        let (text, styles) = make_row(" \u{202b}", 4, None);
        let layout = BidiLayout::compute(&text, &styles, 4).expect("has an embedding");
        assert!((0..4).all(|column| !layout.is_rtl_at(column)));
    }

    #[test]
    fn only_right_to_left_text_needs_a_layout() {
        for needed in ['ش', '١', '\u{200f}', '\u{202e}', '\u{1e900}', '\u{2067}'] {
            assert!(requires_bidi(&['a', needed]), "{needed:?}");
        }
        for not_needed in ['é', '界', '─', '\u{0651}', '\u{200e}', '\u{202c}'] {
            assert!(!requires_bidi(&['a', not_needed]), "{not_needed:?}");
        }
    }
}
