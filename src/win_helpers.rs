use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, IDC_HAND, LoadCursorW, SetCursor};

const CF_UNICODETEXT: u32 = 13;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(hwnd: *mut core::ffi::c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> *mut core::ffi::c_void;
    fn SetClipboardData(format: u32, mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut core::ffi::c_void;
    fn GlobalLock(mem: *mut core::ffi::c_void) -> *const u16;
    fn GlobalUnlock(mem: *mut core::ffi::c_void) -> i32;
    fn GlobalFree(mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

/// Read single-line Unicode text from the Windows clipboard (`CF_UNICODETEXT`).
pub fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 4096 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(handle);
            let cleaned: String = s.chars().filter(|c| !c.is_control()).collect();
            (!cleaned.is_empty()).then_some(cleaned)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Write Unicode text to the Windows clipboard (`CF_UNICODETEXT`).
pub fn write_clipboard_text(text: &str) -> bool {
    const GMEM_MOVEABLE: u32 = 0x0002;
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes = units.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let ok = (|| {
            if EmptyClipboard() == 0 {
                return false;
            }
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if mem.is_null() {
                return false;
            }
            let dst = GlobalLock(mem) as *mut u16;
            if dst.is_null() {
                let _ = GlobalFree(mem);
                return false;
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
            let _ = GlobalUnlock(mem);
            if SetClipboardData(CF_UNICODETEXT, mem).is_null() {
                let _ = GlobalFree(mem);
                return false;
            }
            true
        })();
        let _ = CloseClipboard();
        ok
    }
}

/// Set the Win32 mouse cursor to pointing hand or default arrow.
pub fn set_hand_cursor(hand: bool) {
    unsafe {
        let id = if hand { IDC_HAND } else { IDC_ARROW };
        if let Ok(cursor) = LoadCursorW(None, id) {
            let _ = SetCursor(Some(cursor));
        }
    }
}

/// Delete the last whitespace-delimited word from a single-line string.
pub fn delete_last_word(s: &mut String) -> bool {
    let orig = s.len();
    while s.ends_with(|c: char| c.is_whitespace()) {
        s.pop();
    }
    while let Some(c) = s.chars().next_back() {
        if c.is_whitespace() {
            break;
        }
        s.pop();
    }
    s.len() != orig
}

/// Selection state measured in UTF-8 character indices (safe for all Unicode text).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: usize,
    pub cursor: usize,
}

impl TextSelection {
    pub fn clamp(&mut self, text: &str) {
        let max = text.chars().count();
        self.anchor = self.anchor.min(max);
        self.cursor = self.cursor.min(max);
    }

    pub fn range(&self) -> (usize, usize) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.cursor
    }

    pub fn select_all(&mut self, text: &str) {
        self.anchor = 0;
        self.cursor = text.chars().count();
    }

    pub fn collapse_to(&mut self, pos: usize) {
        self.anchor = pos;
        self.cursor = pos;
    }

    pub fn selected_slice<'a>(&self, text: &'a str) -> &'a str {
        let (a, b) = self.range();
        let start = char_to_byte(text, a);
        let end = char_to_byte(text, b);
        &text[start..end]
    }

    pub fn delete_selected(&mut self, text: &mut String) -> bool {
        self.clamp(text);
        if !self.has_selection() {
            return false;
        }
        let (a, b) = self.range();
        let start = char_to_byte(text, a);
        let end = char_to_byte(text, b);
        text.replace_range(start..end, "");
        self.collapse_to(a);
        true
    }

    pub fn insert(&mut self, text: &mut String, insert: &str) {
        self.clamp(text);
        let (a, b) = self.range();
        let start = char_to_byte(text, a);
        let end = char_to_byte(text, b);
        text.replace_range(start..end, insert);
        let new_pos = a + insert.chars().count();
        self.collapse_to(new_pos);
    }

    pub fn backspace(&mut self, text: &mut String) -> bool {
        self.clamp(text);
        if self.delete_selected(text) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let prev = self.cursor - 1;
        let start = char_to_byte(text, prev);
        let end = char_to_byte(text, self.cursor);
        text.replace_range(start..end, "");
        self.collapse_to(prev);
        true
    }

    pub fn backspace_word(&mut self, text: &mut String) -> bool {
        self.clamp(text);
        if self.delete_selected(text) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let end = char_to_byte(text, self.cursor);
        let mut head = text[..end].to_string();
        if !delete_last_word(&mut head) {
            return false;
        }
        let new_cursor = head.chars().count();
        let tail = text[end..].to_string();
        text.clear();
        text.push_str(&head);
        text.push_str(&tail);
        self.collapse_to(new_cursor);
        true
    }
}

pub fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(b, _)| b)
}

/// Find the closest char boundary index for a relative pixel offset inside an input box.
pub fn closest_char_index(xs: &[f32], rel_x: f32) -> usize {
    if xs.is_empty() || rel_x <= 0. {
        return 0;
    }
    let mut best = 0;
    let mut best_dist = (rel_x - xs[0]).abs();
    for (i, &x) in xs.iter().enumerate().skip(1) {
        let d = (rel_x - x).abs();
        if d < best_dist {
            best_dist = d;
            best = i;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_last_word_cleanly() {
        let mut s = "breaking bad   ".to_string();
        assert!(delete_last_word(&mut s));
        assert_eq!(s, "breaking ");
        assert!(delete_last_word(&mut s));
        assert_eq!(s, "");
        assert!(!delete_last_word(&mut s));
    }

    #[test]
    fn selection_select_all_replace_copy_backspace() {
        let mut s = "Inception".to_string();
        let mut sel = TextSelection::default();
        sel.select_all(&s);
        assert_eq!(sel.selected_slice(&s), "Inception");
        sel.insert(&mut s, "Dune");
        assert_eq!(s, "Dune");
        assert!(!sel.has_selection());
        sel.anchor = 1;
        sel.cursor = 3;
        assert_eq!(sel.selected_slice(&s), "un");
        assert!(sel.backspace(&mut s));
        assert_eq!(s, "De");
        assert_eq!(sel.cursor, 1);
        sel.collapse_to(2);
        assert!(sel.backspace_word(&mut s));
        assert_eq!(s, "");
    }

    #[test]
    fn hit_tests_closest_char_boundary() {
        let xs = [0., 8., 16., 25., 32.];
        assert_eq!(closest_char_index(&xs, -5.), 0);
        assert_eq!(closest_char_index(&xs, 11.), 1);
        assert_eq!(closest_char_index(&xs, 13.), 2);
        assert_eq!(closest_char_index(&xs, 100.), 4);
    }
}
