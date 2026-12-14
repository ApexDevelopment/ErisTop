use std::collections::VecDeque;

use rustc_hash::FxHashMap;

use crate::term::{char_count, fx, luresize, uresize};

#[derive(Debug, Clone, Copy, Default)]
pub struct MouseLoc {
    pub line: i32,
    pub col: i32,
    pub height: i32,
    pub width: i32,
}

impl MouseLoc {
    #[inline]
    pub fn contains(self, col: i32, line: i32) -> bool {
        col >= self.col && col < self.col + self.width && line >= self.line && line < self.line + self.height
    }
}

#[derive(Debug, Clone, Default)]
pub struct TextEdit {
    pub text: String,
    pos: usize,  // byte offset
    upos: usize, // char offset
    numeric: bool,
}

impl TextEdit {
    pub fn new(text: String, numeric: bool) -> Self {
        let pos = text.len();
        let upos = char_count(&text);
        Self { text, pos, upos, numeric }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.pos = 0;
        self.upos = 0;
    }

    pub fn command(&mut self, key: &str) -> bool {
        match key {
            "left" if self.upos > 0 => {
                self.upos -= 1;
                self.pos = uresize(&self.text, self.upos, false).len();
            }
            "right" if self.pos < self.text.len() => {
                self.upos += 1;
                self.pos = uresize(&self.text, self.upos, false).len();
            }
            "home" if !self.text.is_empty() && self.pos > 0 => {
                self.pos = 0;
                self.upos = 0;
            }
            "end" if !self.text.is_empty() && self.pos < self.text.len() => {
                self.pos = self.text.len();
                self.upos = char_count(&self.text);
            }
            "backspace" if self.pos > 0 => {
                self.upos -= 1;
                let prev_byte = uresize(&self.text, self.upos, false).len();
                self.text.drain(prev_byte..self.pos);
                self.pos = prev_byte;
            }
            "delete" if self.pos < self.text.len() => {
                if let Some(ch) = self.text[self.pos..].chars().next() {
                    self.text.drain(self.pos..self.pos + ch.len_utf8());
                }
            }
            "space" if !self.numeric => {
                self.text.insert(self.pos, ' ');
                self.pos += 1;
                self.upos += 1;
            }
            other if char_count(other) == 1 && self.text.len() < 4096 => {
                if self.numeric && !other.bytes().all(|b| b.is_ascii_digit()) {
                    return false;
                }
                self.text.insert_str(self.pos, other);
                self.pos += other.len();
                self.upos += 1;
            }
            _ => return false,
        }
        true
    }

    pub fn render(&self, limit: usize) -> String {
        if self.text.is_empty() {
            return format!("{} {}", fx::UL, fx::UUL);
        }
        let total_chars = char_count(&self.text);
        let (window, c_upos) = if limit > 0 && total_chars + 1 > limit {
            let half = (limit as f64 / 2.0).round() as usize;
            let before = &self.text[..self.pos];
            let after = &self.text[self.pos..];
            let first = if self.upos + half > total_chars {
                luresize(before, limit.saturating_sub(total_chars - self.upos), false)
            } else if self.upos <= half {
                before
            } else {
                luresize(before, half, false)
            };
            let first_len = char_count(first);
            let rest = uresize(after, limit.saturating_sub(first_len), false);
            (format!("{first}{rest}"), first_len)
        } else {
            (self.text.clone(), self.upos)
        };

        let w_len = char_count(&window);
        if c_upos == 0 {
            let first = uresize(&window, 1, false);
            let rest = &window[first.len()..];
            format!("{}{first}{}{rest}", fx::UL, fx::UUL)
        } else if c_upos >= w_len {
            format!("{window}{} {}", fx::UL, fx::UUL)
        } else {
            let left = uresize(&window, c_upos, false);
            let rem = &window[left.len()..];
            let ch = uresize(rem, 1, false);
            let right = &rem[ch.len()..];
            format!("{left}{}{ch}{}{right}", fx::UL, fx::UUL)
        }
    }
}

#[derive(Debug, Default)]
pub struct InputState {
    pub mouse_pos: [i32; 2],
    pub mouse_mappings: FxHashMap<String, MouseLoc>,
    pub dragging_scroll: bool,
    pub history: VecDeque<String>,
    pub old_filter: String,
    pub last_timer_press_ms: u64,
    pub filter_edit: TextEdit,
}

impl InputState {
    pub fn new() -> Self {
        let mut history = VecDeque::with_capacity(50);
        for _ in 0..50 {
            history.push_back(String::new());
        }
        Self {
            mouse_pos: [0, 0],
            mouse_mappings: FxHashMap::default(),
            dragging_scroll: false,
            history,
            old_filter: String::new(),
            last_timer_press_ms: 0,
            filter_edit: TextEdit::default(),
        }
    }

    pub fn record_key(&mut self, key: &str) {
        if !key.is_empty() {
            if self.history.len() >= 50 {
                self.history.pop_front();
            }
            self.history.push_back(key.to_string());
        }
    }

    pub fn all_history_eq(&self, target: &str) -> bool {
        !self.history.is_empty() && self.history.iter().all(|s| s == target)
    }

    /// Decode a single key or mouse event from raw terminal input bytes.
    /// Returns `(decoded_key, bytes_consumed)`.
    pub fn decode_raw(
        &mut self,
        raw: &[u8],
        proc_filtering: bool,
        menu_active: bool,
        menu_mouse: &FxHashMap<String, MouseLoc>,
    ) -> Option<(String, usize)> {
        if raw.is_empty() {
            return None;
        }

        // Single ESC byte
        if raw[0] == 0x1b {
            if raw.len() == 1 {
                return Some(("escape".into(), 1));
            }
            // SGR Mouse sequence: ESC [ < btn ; col ; row (M|m)
            if raw.len() >= 3 && raw[1] == b'[' && raw[2] == b'<' {
                if let Some(end_rel) = raw[3..].iter().position(|&b| b == b'M' || b == b'm') {
                    let consumed = 3 + end_rel + 1;
                    let term_ch = raw[consumed - 1];
                    let body = std::str::from_utf8(&raw[3..consumed - 1]).unwrap_or("");
                    let parts: Vec<&str> = body.split(';').collect();
                    if parts.len() == 3
                        && let (Ok(btn), Ok(col), Ok(line)) =
                            (parts[0].parse::<i32>(), parts[1].parse::<i32>(), parts[2].parse::<i32>())
                    {
                        self.mouse_pos = [col, line];
                        let event = match (btn, term_ch) {
                            (0, b'M') => "mouse_click",
                            (32, _) => "mouse_drag",
                            (0, b'm') => "mouse_release",
                            (64, _) => "mouse_scroll_up",
                            (65, _) => "mouse_scroll_down",
                            _ => "",
                        };
                        if event.is_empty() {
                            return Some((String::new(), consumed));
                        }
                        if proc_filtering {
                            return Some((
                                if event == "mouse_click" { "mouse_click".into() } else { String::new() },
                                consumed,
                            ));
                        }
                        if event == "mouse_click" {
                            let map = if menu_active { menu_mouse } else { &self.mouse_mappings };
                            for (mapped_key, loc) in map {
                                if loc.contains(col, line) {
                                    return Some((mapped_key.clone(), consumed));
                                }
                            }
                        }
                        return Some((event.into(), consumed));
                    }
                    return Some((String::new(), consumed));
                }
                return Some((String::new(), raw.len()));
            }

            // CSI sequences ESC [ ...
            if raw[1] == b'[' {
                // Find final byte in 0x40..=0x7E
                let mut end = 2;
                while end < raw.len() && !(0x40..=0x7E).contains(&raw[end]) {
                    end += 1;
                }
                if end < raw.len() {
                    let seq = &raw[1..=end];
                    let consumed = end + 1;
                    let key = match seq {
                        b"[A" => "up",
                        b"[B" => "down",
                        b"[C" => "right",
                        b"[D" => "left",
                        b"[H" | b"[1~" => "home",
                        b"[F" | b"[4~" => "end",
                        b"[2~" | b"[4h" => "insert",
                        b"[3~" | b"[P" => "delete",
                        b"[5~" => "page_up",
                        b"[6~" => "page_down",
                        b"[Z" => "shift_tab",
                        b"[15~" => "f5",
                        b"[17~" => "f6",
                        b"[18~" => "f7",
                        b"[19~" => "f8",
                        b"[20~" => "f9",
                        b"[21~" => "f10",
                        b"[23~" => "f11",
                        b"[24~" => "f12",
                        _ => "",
                    };
                    return Some((key.into(), consumed));
                }
                return Some(("escape".into(), 1));
            }

            // SS3 sequences ESC O ...
            if raw[1] == b'O' && raw.len() >= 3 {
                let key = match raw[2] {
                    b'A' => "up",
                    b'B' => "down",
                    b'C' => "right",
                    b'D' => "left",
                    b'H' => "home",
                    b'F' => "end",
                    b'P' => "f1",
                    b'Q' => "f2",
                    b'R' => "f3",
                    b'S' => "f4",
                    _ => "",
                };
                return Some((key.into(), 3));
            }

            return Some(("escape".into(), 1));
        }

        // Control / single ASCII keys
        match raw[0] {
            0x12 => Some(("ctrl_r".into(), 1)),
            b'\n' | b'\r' => Some(("enter".into(), 1)),
            b' ' => Some(("space".into(), 1)),
            0x7f | 0x08 => Some(("backspace".into(), 1)),
            b'\t' => Some(("tab".into(), 1)),
            b if b < 0x20 => Some((String::new(), 1)),
            _ => {
                // Decode one UTF-8 scalar
                let s = std::str::from_utf8(raw).ok().or_else(|| {
                    for len in (1..=4.min(raw.len())).rev() {
                        if let Ok(valid) = std::str::from_utf8(&raw[..len]) {
                            return Some(valid);
                        }
                    }
                    None
                });
                if let Some(valid) = s
                    && let Some(ch) = valid.chars().next()
                {
                    let len = ch.len_utf8();
                    return Some((valid[..len].to_string(), len));
                }
                Some((String::new(), 1))
            }
        }
    }
}
