//! Cursor and selection operations on ropes. No whole-document layout or copies for typing.
use crate::document::Document;
use ropey::Rope;
use std::ops::Range;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    PageUp(usize),
    PageDown(usize),
    Home,
    End,
    Start,
    Finish,
}
#[derive(Clone, Debug, Default)]
pub struct Editor {
    /// UTF-8 byte offsets, always at character boundaries.
    pub head: usize,
    pub anchor: usize,
    column: Option<usize>,
}
pub fn line_range(text: &Rope, line: usize) -> Range<usize> {
    let line = line.min(text.len_lines() - 1);
    let start = text.line_to_byte(line);
    let mut end = if line + 1 < text.len_lines() {
        text.line_to_byte(line + 1)
    } else {
        text.len_bytes()
    };
    if end > start && text.byte(end - 1) == b'\n' {
        end -= 1;
        if end > start && text.byte(end - 1) == b'\r' {
            end -= 1;
        }
    }
    start..end
}

impl Editor {
    pub fn selection(&self) -> Range<usize> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }
    pub fn clamp(&mut self, text: &Rope) {
        for position in [&mut self.head, &mut self.anchor] {
            *position = (*position).min(text.len_bytes());
            *position = text.char_to_byte(text.byte_to_char(*position));
        }
    }
    pub fn set_cursor(&mut self, text: &Rope, byte: usize, extend: bool) {
        self.head = byte.min(text.len_bytes());
        self.clamp(text);
        if !extend {
            self.anchor = self.head;
        }
        self.column = None;
    }
    pub fn select_all(&mut self, text: &Rope) {
        self.anchor = 0;
        self.head = text.len_bytes();
        self.column = None;
    }
    pub fn selected_text(&self, text: &Rope) -> String {
        text.byte_slice(self.selection()).to_string()
    }
    pub fn insert(&mut self, document: &mut Document, text: &str) -> Result<bool, String> {
        self.clamp(&document.text);
        let range = self.selection();
        if document.text.len_bytes() - range.len() + text.len() > 256 * 1024 * 1024 {
            return Err("Text documents are limited to 256 MiB.".into());
        }
        let revision = document.revision;
        document.replace_bytes(range.clone(), text)?;
        self.head = range.start + text.len();
        self.anchor = self.head;
        self.column = None;
        Ok(document.revision != revision)
    }
    pub fn newline(&mut self, document: &mut Document) -> Result<bool, String> {
        let mut crlf = false;
        let mut offset = 0;
        for chunk in document.text.chunks() {
            if let Some(index) = memchr::memchr(b'\n', chunk.as_bytes()) {
                let position = offset + index;
                crlf = position > 0 && document.text.byte(position - 1) == b'\r';
                break;
            }
            offset += chunk.len();
        }
        self.insert(document, if crlf { "\r\n" } else { "\n" })
    }
    pub fn delete(
        &mut self,
        document: &mut Document,
        backwards: bool,
        word: bool,
    ) -> Result<bool, String> {
        self.clamp(&document.text);
        if self.selection().is_empty() {
            self.anchor = if word {
                word_boundary(&document.text, self.head, !backwards)
            } else {
                grapheme_boundary(&document.text, self.head, !backwards)
            };
        }
        self.insert(document, "")
    }
    pub fn undo(&mut self, document: &mut Document, redo: bool) -> bool {
        let position = if redo {
            document.redo_cursor()
        } else {
            document.undo_cursor()
        };
        if let Some(position) = position {
            self.head = position;
            self.anchor = position;
            self.column = None;
            true
        } else {
            false
        }
    }
    pub fn move_cursor(&mut self, text: &Rope, motion: Motion, extend: bool) {
        self.clamp(text);
        if !extend && !self.selection().is_empty() && matches!(motion, Motion::Left | Motion::Right)
        {
            self.head = if matches!(motion, Motion::Left) {
                self.selection().start
            } else {
                self.selection().end
            };
            self.anchor = self.head;
            self.column = None;
            return;
        }
        let line = text.byte_to_line(self.head);
        let range = line_range(text, line);
        let vertical = matches!(
            motion,
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_)
        );
        let next = match motion {
            Motion::Left => grapheme_boundary(text, self.head, false),
            Motion::Right => grapheme_boundary(text, self.head, true),
            Motion::WordLeft => word_boundary(text, self.head, false),
            Motion::WordRight => word_boundary(text, self.head, true),
            Motion::Home => range.start,
            Motion::End => range.end,
            Motion::Start => 0,
            Motion::Finish => text.len_bytes(),
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_) => {
                let column = *self.column.get_or_insert_with(|| {
                    text.byte_to_char(self.head) - text.byte_to_char(range.start)
                });
                let target = match motion {
                    Motion::Up => line.saturating_sub(1),
                    Motion::PageUp(n) => line.saturating_sub(n),
                    Motion::Down => (line + 1).min(text.len_lines() - 1),
                    Motion::PageDown(n) => (line + n).min(text.len_lines() - 1),
                    _ => unreachable!(),
                };
                let range = line_range(text, target);
                text.char_to_byte(
                    (text.byte_to_char(range.start) + column).min(text.byte_to_char(range.end)),
                )
            }
        };
        self.head = next;
        if !extend {
            self.anchor = self.head;
        }
        if !vertical {
            self.column = None;
        }
    }
    pub fn select_word(&mut self, text: &Rope, byte: usize) {
        self.set_cursor(text, byte, false);
        if self.head == text.len_bytes() {
            return;
        }
        let character = text.byte_to_char(self.head);
        let category = class(text.char(character));
        let mut start = character;
        let mut end = character;
        for c in text.chars_at(character).reversed() {
            if class(c) != category {
                break;
            }
            start -= 1;
        }
        for c in text.chars_at(character) {
            if class(c) != category {
                break;
            }
            end += 1;
        }
        self.anchor = text.char_to_byte(start);
        self.head = text.char_to_byte(end);
    }
}
fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}
fn word_boundary(text: &Rope, byte: usize, forward: bool) -> usize {
    let character = text.byte_to_char(byte);
    if forward {
        let mut index = character;
        let mut iter = text.chars_at(character).peekable();
        let Some(first) = iter.next() else {
            return byte;
        };
        let category = class(first);
        index += 1;
        while iter.peek().is_some_and(|&c| class(c) == category) {
            iter.next();
            index += 1;
        }
        if category != 0 {
            while iter.peek().is_some_and(|c| c.is_whitespace()) {
                iter.next();
                index += 1;
            }
        }
        text.char_to_byte(index)
    } else {
        let mut index = character;
        let mut category = None;
        for c in text.chars_at(character).reversed() {
            if category.is_none() && c.is_whitespace() {
                index -= 1;
                continue;
            }
            let current = class(c);
            if category.is_some_and(|previous| previous != current) {
                break;
            }
            category = Some(current);
            index -= 1;
        }
        text.char_to_byte(index)
    }
}
fn grapheme_boundary(text: &Rope, byte: usize, forward: bool) -> usize {
    let mut cursor = GraphemeCursor::new(byte, text.len_bytes(), true);
    let (mut chunk, mut start, _, _) = text.chunk_at_byte(byte);
    loop {
        let result = if forward {
            cursor.next_boundary(chunk, start)
        } else {
            cursor.prev_boundary(chunk, start)
        };
        match result {
            Ok(Some(position)) => return position,
            Ok(None) => return if forward { text.len_bytes() } else { 0 },
            Err(GraphemeIncomplete::NextChunk) => {
                let next = start + chunk.len();
                (chunk, start, _, _) = text.chunk_at_byte(next);
            }
            Err(GraphemeIncomplete::PrevChunk) => {
                (chunk, start, _, _) = text.chunk_at_byte(start.saturating_sub(1));
            }
            Err(GraphemeIncomplete::PreContext(offset)) => {
                let (context, context_start, _, _) = text.chunk_at_byte(offset.saturating_sub(1));
                cursor.provide_context(&context[..offset - context_start], context_start);
            }
            Err(GraphemeIncomplete::InvalidOffset) => return byte,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_selection_line_split_join_and_undo_preserve_bytes() {
        let mut doc = Document::new("");
        let mut editor = Editor::default();
        editor.insert(&mut doc, "one\r\n🙂two\r\n").unwrap();
        editor.move_cursor(&doc.text, Motion::Start, false);
        editor.move_cursor(&doc.text, Motion::Down, false);
        editor.move_cursor(&doc.text, Motion::Right, false);
        editor.newline(&mut doc).unwrap();
        assert_eq!(doc.content(), "one\r\n🙂\r\ntwo\r\n");
        editor.delete(&mut doc, true, false).unwrap();
        assert_eq!(doc.content(), "one\r\n🙂two\r\n");
        editor.select_all(&doc.text);
        editor.insert(&mut doc, "replacement").unwrap();
        assert_eq!(doc.content(), "replacement");
        assert!(editor.undo(&mut doc, false));
        assert_eq!(doc.content(), "one\r\n🙂two\r\n");
        assert!(editor.undo(&mut doc, true));
        assert_eq!(doc.content(), "replacement");
    }
    #[test]
    fn grapheme_arrows_and_deletion_cross_rope_chunks() {
        let mut doc = Document::new(&format!("{}e\u{301}👩‍💻\r\nx", "a".repeat(1020)));
        let mut editor = Editor {
            head: doc.text.len_bytes() - 1,
            anchor: doc.text.len_bytes() - 1,
            ..Default::default()
        };
        for expected in ["\r\n", "👩‍💻", "e\u{301}"] {
            let old = editor.head;
            editor.move_cursor(&doc.text, Motion::Left, false);
            assert_eq!(doc.text.byte_slice(editor.head..old).to_string(), expected);
        }
        editor.delete(&mut doc, false, false).unwrap();
        assert!(!doc.content().contains("e\u{301}"));
    }
    #[test]
    fn shifts_select_across_lines_and_vertical_motion_preserves_column() {
        let doc = Document::new("abcdef\nx\nabcdef\n");
        let mut editor = Editor::default();
        editor.set_cursor(&doc.text, 5, false);
        editor.move_cursor(&doc.text, Motion::Down, true);
        assert_eq!(editor.selected_text(&doc.text), "f\nx");
        editor.move_cursor(&doc.text, Motion::Down, true);
        assert_eq!(editor.head, 14);
        editor.move_cursor(&doc.text, Motion::Home, false);
        assert_eq!(editor.head, 9);
    }
    #[test]
    fn lf_indexing_agrees_with_diff_for_cr_and_unicode_separators() {
        let text = "a\rb\u{2028}c\r\nd\n";
        let doc = Document::new(text);
        let lines = crate::diff::Lines::new(text);
        assert_eq!(doc.text.len_lines(), lines.len() + 1);
        for n in 0..lines.len() {
            assert_eq!(doc.text.line_to_byte(n), lines.offset(n));
        }
    }
    #[test]
    fn word_navigation_stops_before_each_word_and_preserves_utf8() {
        let doc = Document::new("hello world  café.end");
        let mut editor = Editor::default();
        for expected in [6, 13, 18, 19, 22] {
            editor.move_cursor(&doc.text, Motion::WordRight, false);
            assert_eq!(editor.head, expected);
        }
        for expected in [19, 18, 13, 6, 0] {
            editor.move_cursor(&doc.text, Motion::WordLeft, false);
            assert_eq!(editor.head, expected);
        }
    }
}
