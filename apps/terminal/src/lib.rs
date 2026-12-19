//! Terminal emulator core: a VT100/xterm-subset parser driving a screen
//! buffer with scrollback.
//!
//! The core is a pure state machine: bytes from a program go into
//! [`Terminal::feed`], the grid is read back for rendering. Connecting it to a
//! shell needs a pseudo-terminal, which is a separate step (it requires
//! system calls that this workspace does not allow in safe code).
//!
//! Supported: printable UTF-8, `BS HT LF CR`, cursor movement and positioning
//! (`CUU CUD CUF CUB CHA CUP VPA`), erase (`ED EL ECH`), insert and delete of
//! lines and characters (`IL DL ICH DCH`), colors and attributes (`SGR` with
//! 16, 256 and 24-bit colors, bold, underline, inverse), save and restore
//! cursor, OSC window titles, auto-wrap and scrollback. Wide (double-width)
//! characters are stored in one cell. Unknown sequences are ignored.

use std::collections::VecDeque;

const MAX_PARAMS: usize = 32;
const MAX_OSC_LEN: usize = 4096;
const TAB_WIDTH: usize = 8;

/// A terminal color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// The terminal's default color.
    #[default]
    Default,
    /// Palette index: 0-7 normal, 8-15 bright, 16-255 extended.
    Indexed(u8),
    /// A 24-bit color.
    Rgb(u8, u8, u8),
}

/// Text attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Foreground color.
    pub fg: Color,
    /// Background color.
    pub bg: Color,
    /// Bold text.
    pub bold: bool,
    /// Underlined text.
    pub underline: bool,
    /// Swap foreground and background.
    pub inverse: bool,
}

/// One character cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// The character; a space for empty cells.
    pub ch: char,
    /// How it is drawn.
    pub style: Style,
}

impl Cell {
    const BLANK: Cell = Cell {
        ch: ' ',
        style: Style {
            fg: Color::Default,
            bg: Color::Default,
            bold: false,
            underline: false,
            inverse: false,
        },
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    Csi(Vec<u8>),
    Osc(Vec<u8>),
    OscEscape(Vec<u8>),
}

/// The terminal state.
#[derive(Debug, Clone)]
pub struct Terminal {
    cols: usize,
    rows: usize,
    grid: Vec<Vec<Cell>>,
    row: usize,
    col: usize,
    wrap_pending: bool,
    style: Style,
    saved: (usize, usize, Style),
    scrollback: VecDeque<Vec<Cell>>,
    max_scrollback: usize,
    state: State,
    utf8: Vec<u8>,
    utf8_needed: usize,
    title: String,
}

impl Terminal {
    /// Creates a blank terminal. Sizes below 1 are raised to 1.
    pub fn new(cols: usize, rows: usize, max_scrollback: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            cols,
            rows,
            grid: vec![vec![Cell::BLANK; cols]; rows],
            row: 0,
            col: 0,
            wrap_pending: false,
            style: Style::default(),
            saved: (0, 0, Style::default()),
            scrollback: VecDeque::new(),
            max_scrollback,
            state: State::Ground,
            utf8: Vec::new(),
            utf8_needed: 0,
            title: String::new(),
        }
    }

    /// Number of columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Cursor position as `(row, column)`, zero-based.
    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }

    /// The window title set by the program, empty if none.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The cell at `(row, col)`, if inside the screen.
    pub fn cell(&self, row: usize, col: usize) -> Option<&Cell> {
        self.grid.get(row).and_then(|line| line.get(col))
    }

    /// The text of one screen row without trailing spaces.
    pub fn row_text(&self, row: usize) -> String {
        self.grid
            .get(row)
            .map_or_else(String::new, |line| line_text(line))
    }

    /// The whole screen as text, one line per row, trailing blank lines kept.
    pub fn screen_text(&self) -> String {
        (0..self.rows)
            .map(|row| self.row_text(row))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Number of lines that scrolled off the top.
    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    /// A scrollback line as text; index 0 is the oldest.
    pub fn scrollback_line(&self, index: usize) -> Option<String> {
        self.scrollback.get(index).map(|line| line_text(line))
    }

    /// Changes the size, keeping the top-left content. Lines that no longer
    /// fit vertically move into the scrollback.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        for line in &mut self.grid {
            line.resize(cols, Cell::BLANK);
        }
        // Drop blank lines below the cursor first, then push the top lines out.
        while self.grid.len() > rows {
            let last_is_blank = self
                .grid
                .last()
                .is_some_and(|line| line_text(line).is_empty());
            if last_is_blank && self.grid.len() > self.row + 1 {
                self.grid.pop();
            } else {
                let top = self.grid.remove(0);
                self.push_scrollback(top);
                self.row = self.row.saturating_sub(1);
            }
        }
        while self.grid.len() < rows {
            self.grid.push(vec![Cell::BLANK; cols]);
        }
        self.cols = cols;
        self.rows = rows;
        self.row = self.row.min(rows - 1);
        self.col = self.col.min(cols - 1);
        self.wrap_pending = false;
    }

    /// Processes output from the program.
    pub fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.feed_byte(byte);
        }
    }

    fn feed_byte(&mut self, byte: u8) {
        match std::mem::replace(&mut self.state, State::Ground) {
            State::Ground => self.ground(byte),
            State::Escape => self.escape(byte),
            State::Csi(mut buffer) => match byte {
                0x1b => self.state = State::Escape,
                0x18 | 0x1a => {}
                0x40..=0x7e => self.dispatch_csi(&buffer, byte),
                _ => {
                    if buffer.len() < 256 {
                        buffer.push(byte);
                    }
                    self.state = State::Csi(buffer);
                }
            },
            State::Osc(mut buffer) => match byte {
                0x07 => self.finish_osc(&buffer),
                0x1b => self.state = State::OscEscape(buffer),
                0x18 | 0x1a => {}
                _ => {
                    if buffer.len() < MAX_OSC_LEN {
                        buffer.push(byte);
                    }
                    self.state = State::Osc(buffer);
                }
            },
            State::OscEscape(buffer) => {
                if byte == b'\\' {
                    self.finish_osc(&buffer);
                } else {
                    self.escape(byte);
                }
            }
        }
    }

    fn ground(&mut self, byte: u8) {
        if self.utf8_needed > 0 {
            if byte & 0xc0 == 0x80 {
                self.utf8.push(byte);
                self.utf8_needed -= 1;
                if self.utf8_needed == 0 {
                    let decoded = std::str::from_utf8(&self.utf8)
                        .ok()
                        .and_then(|text| text.chars().next());
                    self.utf8.clear();
                    self.print(decoded.unwrap_or('\u{fffd}'));
                }
                return;
            }
            // Broken sequence: show a replacement and handle this byte afresh.
            self.utf8.clear();
            self.utf8_needed = 0;
            self.print('\u{fffd}');
        }
        match byte {
            0x1b => self.state = State::Escape,
            0x08 => {
                self.wrap_pending = false;
                self.col = self.col.saturating_sub(1);
            }
            0x09 => {
                self.wrap_pending = false;
                self.col = ((self.col / TAB_WIDTH + 1) * TAB_WIDTH).min(self.cols - 1);
            }
            0x0a..=0x0c => self.line_feed(),
            0x0d => {
                self.wrap_pending = false;
                self.col = 0;
            }
            0x00..=0x1f | 0x7f => {}
            0x20..=0x7e => self.print(char::from(byte)),
            0xc2..=0xdf => self.start_utf8(byte, 1),
            0xe0..=0xef => self.start_utf8(byte, 2),
            0xf0..=0xf4 => self.start_utf8(byte, 3),
            _ => self.print('\u{fffd}'),
        }
    }

    fn start_utf8(&mut self, byte: u8, more: usize) {
        self.utf8.clear();
        self.utf8.push(byte);
        self.utf8_needed = more;
    }

    fn escape(&mut self, byte: u8) {
        match byte {
            b'[' => self.state = State::Csi(Vec::new()),
            b']' => self.state = State::Osc(Vec::new()),
            b'7' => self.saved = (self.row, self.col, self.style),
            b'8' => {
                (self.row, self.col, self.style) = self.saved;
                self.row = self.row.min(self.rows - 1);
                self.col = self.col.min(self.cols - 1);
                self.wrap_pending = false;
            }
            b'M' => {
                if self.row == 0 {
                    self.grid.pop();
                    self.grid.insert(0, vec![Cell::BLANK; self.cols]);
                } else {
                    self.row -= 1;
                }
            }
            b'c' => {
                let (cols, rows, max) = (self.cols, self.rows, self.max_scrollback);
                *self = Terminal::new(cols, rows, max);
            }
            0x1b => self.state = State::Escape,
            _ => {}
        }
    }

    fn finish_osc(&mut self, buffer: &[u8]) {
        let text = String::from_utf8_lossy(buffer);
        if let Some(title) = text.strip_prefix("0;").or_else(|| text.strip_prefix("2;")) {
            self.title = title.chars().filter(|c| !c.is_control()).collect();
        }
    }

    fn print(&mut self, ch: char) {
        if self.wrap_pending {
            self.col = 0;
            self.line_feed();
        }
        self.grid[self.row][self.col] = Cell {
            ch,
            style: self.style,
        };
        if self.col + 1 == self.cols {
            self.wrap_pending = true;
        } else {
            self.col += 1;
        }
    }

    fn line_feed(&mut self) {
        self.wrap_pending = false;
        if self.row + 1 == self.rows {
            let top = self.grid.remove(0);
            self.push_scrollback(top);
            self.grid.push(vec![Cell::BLANK; self.cols]);
        } else {
            self.row += 1;
        }
    }

    fn push_scrollback(&mut self, line: Vec<Cell>) {
        if self.max_scrollback == 0 {
            return;
        }
        if self.scrollback.len() == self.max_scrollback {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(line);
    }

    fn dispatch_csi(&mut self, buffer: &[u8], final_byte: u8) {
        if buffer
            .first()
            .is_some_and(|b| matches!(b, b'?' | b'>' | b'<' | b'='))
        {
            return; // private modes are not supported
        }
        let params = parse_params(buffer);
        let arg = |index: usize, default: usize| -> usize {
            match params.get(index).copied().flatten() {
                Some(0) | None => default,
                Some(value) => value as usize,
            }
        };
        self.wrap_pending = false;
        match final_byte {
            b'A' => self.row = self.row.saturating_sub(arg(0, 1)),
            b'B' => self.row = (self.row + arg(0, 1)).min(self.rows - 1),
            b'C' => self.col = (self.col + arg(0, 1)).min(self.cols - 1),
            b'D' => self.col = self.col.saturating_sub(arg(0, 1)),
            b'G' => self.col = (arg(0, 1) - 1).min(self.cols - 1),
            b'd' => self.row = (arg(0, 1) - 1).min(self.rows - 1),
            b'H' | b'f' => {
                self.row = (arg(0, 1) - 1).min(self.rows - 1);
                self.col = (arg(1, 1) - 1).min(self.cols - 1);
            }
            b'J' => self.erase_display(params.first().copied().flatten().unwrap_or(0)),
            b'K' => self.erase_line(params.first().copied().flatten().unwrap_or(0)),
            b'X' => {
                let end = (self.col + arg(0, 1)).min(self.cols);
                for cell in &mut self.grid[self.row][self.col..end] {
                    *cell = Cell::BLANK;
                }
            }
            b'@' => {
                let count = arg(0, 1).min(self.cols - self.col);
                let line = &mut self.grid[self.row];
                line.truncate(self.cols - count);
                for _ in 0..count {
                    line.insert(self.col, Cell::BLANK);
                }
            }
            b'P' => {
                let count = arg(0, 1).min(self.cols - self.col);
                let line = &mut self.grid[self.row];
                line.drain(self.col..self.col + count);
                line.resize(self.cols, Cell::BLANK);
            }
            b'L' => {
                for _ in 0..arg(0, 1).min(self.rows - self.row) {
                    self.grid.pop();
                    self.grid.insert(self.row, vec![Cell::BLANK; self.cols]);
                }
            }
            b'M' => {
                for _ in 0..arg(0, 1).min(self.rows - self.row) {
                    self.grid.remove(self.row);
                    self.grid.push(vec![Cell::BLANK; self.cols]);
                }
            }
            b'm' => self.select_graphic_rendition(&params),
            b's' => self.saved = (self.row, self.col, self.style),
            b'u' => {
                (self.row, self.col, self.style) = self.saved;
                self.row = self.row.min(self.rows - 1);
                self.col = self.col.min(self.cols - 1);
            }
            _ => {}
        }
    }

    fn erase_display(&mut self, mode: u32) {
        match mode {
            0 => {
                self.erase_line(0);
                for line in &mut self.grid[self.row + 1..] {
                    line.fill(Cell::BLANK);
                }
            }
            1 => {
                self.erase_line(1);
                for line in &mut self.grid[..self.row] {
                    line.fill(Cell::BLANK);
                }
            }
            2 => {
                for line in &mut self.grid {
                    line.fill(Cell::BLANK);
                }
            }
            3 => self.scrollback.clear(),
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: u32) {
        let line = &mut self.grid[self.row];
        match mode {
            0 => line[self.col..].fill(Cell::BLANK),
            1 => line[..=self.col].fill(Cell::BLANK),
            2 => line.fill(Cell::BLANK),
            _ => {}
        }
    }

    fn select_graphic_rendition(&mut self, params: &[Option<u32>]) {
        if params.is_empty() {
            self.style = Style::default();
            return;
        }
        let mut index = 0;
        while index < params.len() {
            let code = params[index].unwrap_or(0);
            match code {
                0 => self.style = Style::default(),
                1 => self.style.bold = true,
                4 => self.style.underline = true,
                7 => self.style.inverse = true,
                22 => self.style.bold = false,
                24 => self.style.underline = false,
                27 => self.style.inverse = false,
                30..=37 => self.style.fg = Color::Indexed((code - 30) as u8),
                90..=97 => self.style.fg = Color::Indexed((code - 90 + 8) as u8),
                39 => self.style.fg = Color::Default,
                40..=47 => self.style.bg = Color::Indexed((code - 40) as u8),
                100..=107 => self.style.bg = Color::Indexed((code - 100 + 8) as u8),
                49 => self.style.bg = Color::Default,
                38 | 48 => {
                    let (color, used) = parse_extended_color(&params[index + 1..]);
                    if let Some(color) = color {
                        if code == 38 {
                            self.style.fg = color;
                        } else {
                            self.style.bg = color;
                        }
                    }
                    index += used;
                }
                _ => {}
            }
            index += 1;
        }
    }
}

/// Parses the arguments after `38` or `48`; returns the color and how many
/// parameters were consumed.
fn parse_extended_color(rest: &[Option<u32>]) -> (Option<Color>, usize) {
    let component = |value: Option<u32>| value.unwrap_or(0).min(255) as u8;
    match rest.first().copied().flatten() {
        Some(5) if rest.len() >= 2 => (Some(Color::Indexed(component(rest[1]))), 2),
        Some(2) if rest.len() >= 4 => (
            Some(Color::Rgb(
                component(rest[1]),
                component(rest[2]),
                component(rest[3]),
            )),
            4,
        ),
        _ => (None, rest.len().min(1)),
    }
}

fn parse_params(buffer: &[u8]) -> Vec<Option<u32>> {
    if buffer.is_empty() {
        return Vec::new();
    }
    buffer
        .split(|&b| b == b';')
        .take(MAX_PARAMS)
        .map(|part| {
            let digits: Vec<u8> = part.iter().copied().filter(u8::is_ascii_digit).collect();
            if digits.is_empty() {
                None
            } else {
                let mut value: u32 = 0;
                for digit in digits {
                    value = value
                        .saturating_mul(10)
                        .saturating_add(u32::from(digit - b'0'));
                }
                Some(value.min(65_535))
            }
        })
        .collect()
}

fn line_text(line: &[Cell]) -> String {
    let text: String = line.iter().map(|cell| cell.ch).collect();
    text.trim_end_matches(' ').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(cols: usize, rows: usize) -> Terminal {
        Terminal::new(cols, rows, 100)
    }

    #[test]
    fn prints_text_and_handles_line_endings() {
        let mut t = term(10, 3);
        t.feed(b"ab\r\ncd");
        assert_eq!(t.row_text(0), "ab");
        assert_eq!(t.row_text(1), "cd");
        assert_eq!(t.cursor(), (1, 2));
        // A bare line feed moves down without returning to column 0.
        t.feed(b"\nx");
        assert_eq!(t.row_text(2), "  x");
    }

    #[test]
    fn wraps_at_the_right_edge_only_when_more_text_arrives() {
        let mut t = term(4, 3);
        t.feed(b"abcd");
        assert_eq!(t.cursor(), (0, 3), "cursor waits at the last column");
        t.feed(b"e");
        assert_eq!(t.row_text(0), "abcd");
        assert_eq!(t.row_text(1), "e");
        assert_eq!(t.cursor(), (1, 1));
    }

    #[test]
    fn scrolling_fills_the_scrollback() {
        let mut t = Terminal::new(5, 2, 2);
        t.feed(b"one\r\ntwo\r\nthree\r\nfour");
        assert_eq!(t.screen_text(), "three\nfour");
        assert_eq!(t.scrollback_len(), 2);
        assert_eq!(t.scrollback_line(0).as_deref(), Some("one"));
        t.feed(b"\r\nfive");
        assert_eq!(
            t.scrollback_len(),
            2,
            "oldest lines are dropped at the limit"
        );
        assert_eq!(t.scrollback_line(0).as_deref(), Some("two"));
    }

    #[test]
    fn cursor_movement_and_positioning() {
        let mut t = term(10, 5);
        t.feed(b"\x1b[3;4HX");
        assert_eq!(t.cell(2, 3).map(|c| c.ch), Some('X'));
        t.feed(b"\x1b[2A\x1b[2DY");
        assert_eq!(t.cell(0, 2).map(|c| c.ch), Some('Y'));
        t.feed(b"\x1b[99;99H");
        assert_eq!(t.cursor(), (4, 9), "positions are clamped");
        t.feed(b"\x1b[H");
        assert_eq!(t.cursor(), (0, 0));
        t.feed(b"\x1b[5G\x1b[2d");
        assert_eq!(t.cursor(), (1, 4));
        t.feed(b"ab\x08\x08Z");
        assert_eq!(t.cell(1, 4).map(|c| c.ch), Some('Z'));
    }

    #[test]
    fn tabs_stop_every_eight_columns() {
        let mut t = term(20, 2);
        t.feed(b"a\tb\tc");
        assert_eq!(t.cell(0, 8).map(|c| c.ch), Some('b'));
        assert_eq!(t.cell(0, 16).map(|c| c.ch), Some('c'));
    }

    #[test]
    fn erasing_lines_and_screen() {
        let mut t = term(6, 3);
        t.feed(b"aaaaaa\r\nbbbbbb\r\ncccccc");
        t.feed(b"\x1b[2;3H\x1b[K");
        assert_eq!(t.row_text(1), "bb");
        t.feed(b"\x1b[1K");
        assert_eq!(t.row_text(1), "");
        t.feed(b"\x1b[1;1H\x1b[J");
        assert_eq!(t.screen_text(), "\n\n");
        t.feed(b"zz\x1b[2J\x1b[Hq");
        assert_eq!(t.screen_text(), "q\n\n");
    }

    #[test]
    fn insert_and_delete_characters_and_lines() {
        let mut t = term(6, 3);
        t.feed(b"abcdef\x1b[1;3H\x1b[2P");
        assert_eq!(t.row_text(0), "abef");
        t.feed(b"\x1b[2@");
        assert_eq!(t.row_text(0), "ab  ef");
        t.feed(b"\x1b[1;1H\x1b[2X");
        assert_eq!(t.row_text(0), "    ef");

        let mut t = term(4, 3);
        t.feed(b"1\r\n2\r\n3\x1b[1;1H\x1b[L");
        assert_eq!(t.screen_text(), "\n1\n2");
        t.feed(b"\x1b[M");
        assert_eq!(t.screen_text(), "1\n2\n");
    }

    #[test]
    fn colors_and_attributes() {
        let mut t = term(10, 2);
        t.feed(b"\x1b[1;31mR\x1b[0mN\x1b[38;5;200;48;2;1;2;3mC\x1b[39;49;22m\x1b[4;7mU\x1b[m");
        let red = t.cell(0, 0).expect("cell").style;
        assert_eq!(red.fg, Color::Indexed(1));
        assert!(red.bold);
        assert_eq!(t.cell(0, 1).expect("cell").style, Style::default());
        let custom = t.cell(0, 2).expect("cell").style;
        assert_eq!(custom.fg, Color::Indexed(200));
        assert_eq!(custom.bg, Color::Rgb(1, 2, 3));
        let marked = t.cell(0, 3).expect("cell").style;
        assert_eq!(
            (marked.fg, marked.bg, marked.underline, marked.inverse),
            (Color::Default, Color::Default, true, true)
        );
        t.feed(b"\x1b[92;104mB");
        let bright = t.cell(0, 4).expect("cell").style;
        assert_eq!(
            (bright.fg, bright.bg),
            (Color::Indexed(10), Color::Indexed(12))
        );
    }

    #[test]
    fn utf8_works_across_feed_boundaries_and_recovers_from_errors() {
        let mut t = term(10, 2);
        let bytes = "é日€".as_bytes();
        for byte in bytes {
            t.feed(&[*byte]);
        }
        assert_eq!(t.row_text(0), "é日€");
        t.feed(b"\xe2\x82x\xffy");
        assert_eq!(t.row_text(0), "é日€\u{fffd}x\u{fffd}y");
    }

    #[test]
    fn titles_save_restore_and_reset() {
        let mut t = term(10, 3);
        t.feed(b"\x1b]0;my shell\x07");
        assert_eq!(t.title(), "my shell");
        t.feed(b"\x1b]2;second\x1b\\");
        assert_eq!(t.title(), "second");
        t.feed(b"\x1b]1;ignored\x07");
        assert_eq!(t.title(), "second");

        t.feed(b"\x1b[2;3H\x1b[31m\x1b7\x1b[H\x1b[0m\x1b8X");
        assert_eq!(t.cell(1, 2).expect("cell").style.fg, Color::Indexed(1));
        t.feed(b"\x1bc");
        assert_eq!(t.screen_text(), "\n\n");
        assert_eq!(t.cursor(), (0, 0));
    }

    #[test]
    fn reverse_index_scrolls_down_at_the_top() {
        let mut t = term(4, 2);
        t.feed(b"a\r\nb\x1b[H\x1bM");
        assert_eq!(t.screen_text(), "\na");
    }

    #[test]
    fn resizing_keeps_content_and_clamps_the_cursor() {
        let mut t = Terminal::new(10, 4, 10);
        t.feed(b"line1\r\nline2");
        t.resize(3, 2);
        assert_eq!((t.cols(), t.rows()), (3, 2));
        assert_eq!(t.row_text(0), "lin");
        assert_eq!(t.row_text(1), "lin");
        assert!(t.cursor().0 < 2 && t.cursor().1 < 3);
        t.resize(8, 5);
        assert_eq!(t.rows(), 5);
        t.feed(b"!");
        assert!(t.screen_text().contains('!'));
    }

    #[test]
    fn malformed_input_never_panics() {
        let mut t = term(7, 3);
        let mut noise = Vec::new();
        for round in 0..4u8 {
            for byte in 0..=255u8 {
                noise.push(byte);
                noise.push(byte.wrapping_mul(31).wrapping_add(round));
            }
        }
        t.feed(&noise);
        t.feed(b"\x1b[999999999999999999;99999999999999m\x1b[38;5m\x1b[38;2;1m\x1b[0;0;0;0;0H");
        let long = vec![b'9'; 10_000];
        t.feed(b"\x1b[");
        t.feed(&long);
        t.feed(b"m\x1b]0;");
        t.feed(&long);
        t.feed(b"\x07ok");
        assert!(t.cursor().0 < 3 && t.cursor().1 < 7);
        assert!(t.title().len() <= MAX_OSC_LEN);
    }
}
