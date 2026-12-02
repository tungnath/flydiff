//! Direct editing on a viewport of rope-backed lines. Paint cost is bounded by visible rows.
use crate::theme::Palette;
use eframe::egui::{
    self, Align2, FontId, Id, Pos2, Rect, Sense, Stroke, Vec2,
    text::{CCursor, LayoutJob, TextFormat},
};
use flydiff::{
    diff::{Comparison, Row, changed_spans},
    document::Document,
    editor::{Editor, Motion, line_range},
};
use std::ops::Range;

#[derive(Default)]
pub struct Pane {
    pub editor: Editor,
    pub horizontal: usize,
    pub reveal: bool,
    pub focus: bool,
    visible: Range<usize>,
    pub preedit: String,
    composing: bool,
}
pub struct Config {
    pub id: &'static str,
    pub font_size: f32,
    pub colors: Palette,
    pub scroll: Option<usize>,
    pub auto_scroll: Option<usize>,
}
#[derive(Default)]
pub struct Output {
    pub changed: bool,
    pub side: Option<usize>,
    pub row: Option<usize>,
    pub hunk: Option<usize>,
    pub visible_rows: usize,
    pub save: bool,
    pub navigate: Option<bool>,
    pub error: Option<String>,
}
pub fn focus_id(ui: &egui::Ui, id: &str, side: usize) -> Id {
    ui.make_persistent_id(("text-pane", id, side))
}

pub fn show(
    ui: &mut egui::Ui,
    documents: &mut [Document],
    states: &mut [Pane],
    diff: Option<&Comparison>,
    config: Config,
) -> Output {
    let mut output = Output::default();
    let colors = config.colors;
    let row_height = (config.font_size + 10.0).max(23.0);
    let available = ui.available_rect_before_wrap();
    let count = documents.len();
    let width = (available.width() - 12.0 * (count - 1) as f32) / count as f32;
    let rectangles: Vec<_> = (0..count)
        .map(|side| {
            Rect::from_min_size(
                available.min + Vec2::new(side as f32 * (width + 12.0), 0.0),
                Vec2::new(width, available.height()),
            )
        })
        .collect();
    let responses: Vec<_> = rectangles
        .iter()
        .enumerate()
        .map(|(side, rect)| {
            ui.interact(
                *rect,
                focus_id(ui, config.id, side),
                Sense::click_and_drag(),
            )
        })
        .collect();
    let tail = diff.is_some_and(|d| {
        documents.iter().enumerate().any(|(side, doc)| {
            doc.text.len_lines()
                > if side == 0 {
                    d.left.len()
                } else {
                    d.right.len()
                }
        })
    });
    let total_rows = diff
        .map(|d| d.rows + usize::from(tail))
        .unwrap_or_else(|| {
            documents
                .iter()
                .map(|d| d.text.len_lines())
                .max()
                .unwrap_or(1)
        })
        .max(1);
    let mut scroll_to = config.scroll.or(config.auto_scroll);
    for (side, state) in states.iter_mut().enumerate() {
        if std::mem::take(&mut state.focus) {
            responses[side].request_focus();
        }
        state.editor.clamp(&documents[side].text);
        if state.reveal {
            let line = documents[side].text.byte_to_line(state.editor.head);
            let row = diff
                .and_then(|d| d.line_row(side, line))
                .unwrap_or(if diff.is_some() { total_rows - 1 } else { line });
            if row < state.visible.start || row + 1 >= state.visible.end {
                scroll_to =
                    Some(row.saturating_sub((available.height() / row_height / 2.0) as usize));
            }
            let range = line_range(&documents[side].text, line);
            let chars = ((width - 70.0) / (config.font_size * 0.62)).max(8.0) as usize;
            let head = documents[side].text.byte_to_char(state.editor.head);
            let start = documents[side]
                .text
                .byte_to_char(range.start + state.horizontal.min(range.len()));
            if head < start || head > start + chars.saturating_sub(2) {
                let position = head
                    .saturating_sub(chars / 2)
                    .max(documents[side].text.byte_to_char(range.start));
                state.horizontal = documents[side].text.char_to_byte(position) - range.start;
            }
            state.reveal = false;
        }
        if responses[side].hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
    }
    let mut area = egui::ScrollArea::vertical()
        .id_salt(config.id)
        .auto_shrink([false, false])
        .scroll_source(egui::scroll_area::ScrollSource {
            drag: false,
            ..Default::default()
        });
    if let Some(row) = scroll_to {
        area = area.vertical_scroll_offset(row as f32 * row_height);
    }
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    let shift = ui.input(|i| i.modifiers.shift);
    let mut pointer_hit = vec![false; count];
    let result = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            area.show_rows(ui, row_height, total_rows, |ui, rows| {
                output.visible_rows = rows.len();
                for state in states.iter_mut() {
                    state.visible = rows.clone();
                }
                for row_index in rows {
                    let mapping = if let Some(diff) = diff {
                        diff.row(row_index).unwrap_or_else(|| Row {
                            left: (documents[0].text.len_lines() > diff.left.len())
                                .then_some(diff.left.len()),
                            right: (documents.len() > 1
                                && documents[1].text.len_lines() > diff.right.len())
                            .then_some(diff.right.len()),
                            hunk: None,
                        })
                    } else {
                        Row {
                            left: (row_index < documents[0].text.len_lines()).then_some(row_index),
                            right: (documents.len() > 1
                                && row_index < documents[1].text.len_lines())
                            .then_some(row_index),
                            hunk: None,
                        }
                    };
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_height),
                        Sense::hover(),
                    );
                    for side in 0..count {
                        let state = &mut states[side];
                        let document = &documents[side];
                        let pane = Rect::from_min_size(
                            Pos2::new(rect.left() + side as f32 * (width + 12.0), rect.top()),
                            Vec2::new(width, row_height),
                        );
                        let clip = pane.intersect(ui.clip_rect());
                        let painter = ui.painter().with_clip_rect(clip);
                        let background = if mapping.hunk.is_some() {
                            if side == 0 {
                                colors.removed
                            } else {
                                colors.added
                            }
                        } else if row_index.is_multiple_of(2) {
                            colors.panel
                        } else {
                            colors.alternate
                        };
                        painter.rect_filled(pane, 0.0, background);
                        let Some(line) = (if side == 0 {
                            mapping.left
                        } else {
                            mapping.right
                        })
                        .filter(|&n| n < document.text.len_lines()) else {
                            if pointer.is_some_and(|p| pane.contains(p) && clip.contains(p)) {
                                pointer_hit[side] = true;
                                let response = &responses[side];
                                if response.clicked_by(egui::PointerButton::Primary)
                                    || (response.is_pointer_button_down_on()
                                        && (pressed || response.dragged()))
                                {
                                    let line = diff
                                        .and_then(|d| mapping.hunk.and_then(|h| d.hunks.get(h)))
                                        .map(|h| if side == 0 { h.left.end } else { h.right.end });
                                    let byte = line
                                        .filter(|&n| n < document.text.len_lines())
                                        .map(|n| document.text.line_to_byte(n))
                                        .unwrap_or(document.text.len_bytes());
                                    state.editor.set_cursor(
                                        &document.text,
                                        byte,
                                        !pressed && response.dragged() || shift,
                                    );
                                    response.request_focus();
                                    output.side = Some(side);
                                    output.row = Some(row_index);
                                    output.hunk = mapping.hunk;
                                    ui.ctx().request_repaint();
                                }
                            }
                            continue;
                        };
                        let range = line_range(&document.text, line);
                        let from = document.text.char_to_byte(
                            document
                                .text
                                .byte_to_char(range.start + state.horizontal.min(range.len())),
                        );
                        let to = document.text.char_to_byte(
                            (document.text.byte_to_char(from) + 256)
                                .min(document.text.byte_to_char(range.end)),
                        );
                        let text = document.text.byte_slice(from..to).to_string();
                        let text_rect =
                            Rect::from_min_max(Pos2::new(pane.left() + 58.0, pane.top()), pane.max);
                        let text_origin = text_rect.min + Vec2::new(0.0, 4.0);
                        painter.text(
                            Pos2::new(pane.left() + 47.0, pane.center().y),
                            Align2::RIGHT_CENTER,
                            (line + 1).to_string(),
                            FontId::monospace(11.0),
                            colors.muted,
                        );
                        let span = diff.filter(|_| mapping.hunk.is_some()).and_then(|diff| {
                            let other = if side == 0 {
                                mapping.right.map(|n| (&diff.right, n))
                            } else {
                                mapping.left.map(|n| (&diff.left, n))
                            };
                            other.map(|(lines, n)| {
                                let raw = lines.display(n);
                                let mut start = state.horizontal.min(raw.len());
                                while !raw.is_char_boundary(start) {
                                    start += 1;
                                }
                                let other = raw[start..]
                                    .char_indices()
                                    .nth(256)
                                    .map(|(n, _)| &raw[start..start + n])
                                    .unwrap_or(&raw[start..]);
                                changed_spans(&text, other).0
                            })
                        });
                        let galley = ui.fonts_mut(|fonts| {
                            fonts.layout_job(layout(&text, span, config.font_size, side, colors))
                        });
                        let selection = state.editor.selection();
                        if selection.start < range.end + 1
                            && selection.end > range.start
                            && !selection.is_empty()
                        {
                            let start = char_index(&text, selection.start.saturating_sub(from));
                            let end = char_index(&text, selection.end.saturating_sub(from));
                            let x1 = if selection.start < from {
                                text_rect.left()
                            } else {
                                text_origin.x + galley.pos_from_cursor(CCursor::new(start)).left()
                            };
                            let x2 = if selection.end > to {
                                text_rect.right()
                            } else {
                                text_origin.x + galley.pos_from_cursor(CCursor::new(end)).left()
                            };
                            painter.rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(x1, pane.top()),
                                    Pos2::new(x2.max(x1 + 2.0), pane.bottom()),
                                ),
                                0.0,
                                colors.selection,
                            );
                        }
                        painter.with_clip_rect(text_rect.intersect(clip)).galley(
                            text_origin,
                            galley.clone(),
                            colors.text,
                        );
                        let response = &responses[side];
                        if response.has_focus()
                            && document.text.byte_to_line(state.editor.head) == line
                        {
                            let head = state.editor.head.min(range.end);
                            if from <= head && head <= to {
                                let caret = galley
                                    .pos_from_cursor(CCursor::new(char_index(&text, head - from)))
                                    .translate(text_origin.to_vec2());
                                painter.line_segment(
                                    [
                                        Pos2::new(caret.left(), pane.top() + 3.0),
                                        Pos2::new(caret.left(), pane.bottom() - 3.0),
                                    ],
                                    Stroke::new(1.3_f32, colors.accent),
                                );
                                ui.ctx().output_mut(|o| {
                                    o.mutable_text_under_cursor = true;
                                    o.ime = Some(egui::output::IMEOutput {
                                        rect: rectangles[side],
                                        cursor_rect: caret,
                                    });
                                });
                                if !state.preedit.is_empty() {
                                    painter.text(
                                        caret.min,
                                        Align2::LEFT_TOP,
                                        &state.preedit,
                                        FontId::monospace(config.font_size),
                                        colors.accent,
                                    );
                                }
                            }
                        }
                        let selectable = ui.interact(
                            pane,
                            ui.id().with((config.id, side, row_index)),
                            Sense::hover(),
                        );
                        selectable.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                ui.is_enabled(),
                                !selection.is_empty()
                                    && selection.start <= range.start
                                    && selection.end >= range.end,
                                format!(
                                    "{} line {}: {}",
                                    if side == 0 { "Left" } else { "Right" },
                                    line + 1,
                                    text
                                ),
                            )
                        });
                        if let Some(pointer) =
                            pointer.filter(|p| pane.contains(*p) && clip.contains(*p))
                        {
                            pointer_hit[side] = true;
                            if response.is_pointer_button_down_on()
                                && (pressed || response.dragged())
                                || response.clicked_by(egui::PointerButton::Primary)
                                || response.double_clicked()
                            {
                                let cursor = galley.cursor_from_pos(pointer - text_origin);
                                let byte = from
                                    + text
                                        .char_indices()
                                        .nth(cursor.index)
                                        .map(|(n, _)| n)
                                        .unwrap_or(text.len());
                                if response.double_clicked() {
                                    state.editor.select_word(&document.text, byte);
                                } else {
                                    state.editor.set_cursor(
                                        &document.text,
                                        byte,
                                        !pressed && response.dragged() || shift,
                                    );
                                }
                                response.request_focus();
                                state.preedit.clear();
                                state.composing = false;
                                output.side = Some(side);
                                output.row = Some(row_index);
                                output.hunk = mapping.hunk;
                                ui.ctx().request_repaint();
                            }
                        }
                    }
                }
            })
        })
        .inner;
    for side in 0..count {
        let response = &responses[side];
        // A focused clickable widget also reports Space/Enter as clicked().
        // Only pointer clicks may reposition a text caret.
        if response.clicked_by(egui::PointerButton::Primary) && !pointer_hit[side] {
            let end = documents[side].text.len_bytes();
            states[side]
                .editor
                .set_cursor(&documents[side].text, end, shift);
            states[side].reveal = true;
            response.request_focus();
            output.side = Some(side);
            ui.ctx().request_repaint();
        }
        if ui.memory(|m| m.has_focus(response.id)) && ui.is_enabled() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            output.side = Some(side);
            let page = (result.inner_rect.height() / row_height).max(1.0) as usize;
            let events = ui.ctx().input_mut(|i| std::mem::take(&mut i.events));
            let mut remaining = Vec::new();
            for event in events {
                let result = input(
                    &event,
                    &mut documents[side],
                    &mut states[side],
                    ui.ctx(),
                    page,
                    &mut output,
                );
                match result {
                    Ok(false) => remaining.push(event),
                    Ok(true) => {}
                    Err(error) => output.error = Some(error),
                }
            }
            ui.ctx()
                .input_mut(|i| i.events.splice(0..0, remaining).for_each(drop));
        } else {
            states[side].preedit.clear();
            states[side].composing = false;
        }
    }
    output
}

fn input(
    event: &egui::Event,
    document: &mut Document,
    state: &mut Pane,
    ctx: &egui::Context,
    page: usize,
    output: &mut Output,
) -> Result<bool, String> {
    use egui::{Event, ImeEvent, Key};
    let revision = document.revision;
    let mut reveal = true;
    match event {
        Event::Text(text) if !state.composing => {
            state.editor.insert(document, text)?;
        }
        Event::Paste(text) => {
            state.preedit.clear();
            state.composing = false;
            state.editor.insert(document, text)?;
        }
        Event::Copy => {
            ctx.copy_text(state.editor.selected_text(&document.text));
            reveal = false;
        }
        Event::Cut => {
            ctx.copy_text(state.editor.selected_text(&document.text));
            state.editor.insert(document, "")?;
        }
        Event::Ime(ImeEvent::Enabled) => {
            state.composing = true;
        }
        Event::Ime(ImeEvent::Preedit(text)) => {
            state.composing = true;
            state.preedit = text.clone();
        }
        Event::Ime(ImeEvent::Commit(text)) => {
            if !text.is_empty() {
                state.editor.insert(document, text)?;
            }
            state.preedit.clear();
            state.composing = false;
        }
        Event::Ime(ImeEvent::Disabled) => {
            state.preedit.clear();
            state.composing = false;
        }
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            let motion = match key {
                Key::ArrowLeft => Some(if modifiers.ctrl || modifiers.alt {
                    Motion::WordLeft
                } else {
                    Motion::Left
                }),
                Key::ArrowRight => Some(if modifiers.ctrl || modifiers.alt {
                    Motion::WordRight
                } else {
                    Motion::Right
                }),
                Key::ArrowUp => Some(Motion::Up),
                Key::ArrowDown => Some(Motion::Down),
                Key::PageUp => Some(Motion::PageUp(page)),
                Key::PageDown => Some(Motion::PageDown(page)),
                Key::Home => Some(if modifiers.command {
                    Motion::Start
                } else {
                    Motion::Home
                }),
                Key::End => Some(if modifiers.command {
                    Motion::Finish
                } else {
                    Motion::End
                }),
                _ => None,
            };
            if state.composing && !matches!(key, Key::Escape) {
                return Ok(false);
            }
            if let Some(motion) = motion {
                state
                    .editor
                    .move_cursor(&document.text, motion, modifiers.shift);
            } else {
                match key {
                    Key::A if modifiers.command => {
                        state.editor.select_all(&document.text);
                        reveal = false;
                    }
                    Key::Z if modifiers.command => {
                        state.editor.undo(document, modifiers.shift);
                    }
                    Key::Y if modifiers.command => {
                        state.editor.undo(document, true);
                    }
                    Key::S if modifiers.command => {
                        output.save = true;
                        reveal = false;
                    }
                    Key::F7 => {
                        output.navigate = Some(!modifiers.shift);
                        reveal = false;
                    }
                    Key::Enter => {
                        state.editor.newline(document)?;
                    }
                    Key::Tab if !modifiers.command && !modifiers.shift => {
                        state.editor.insert(document, "    ")?;
                    }
                    Key::Backspace => {
                        state.editor.delete(document, true, modifiers.command)?;
                    }
                    Key::Delete => {
                        state.editor.delete(document, false, modifiers.command)?;
                    }
                    Key::Escape => {
                        state.preedit.clear();
                        state.composing = false;
                        state.editor.anchor = state.editor.head;
                    }
                    _ => return Ok(false),
                }
            }
        }
        _ => return Ok(false),
    }
    output.changed |= document.revision != revision;
    state.reveal |= reveal;
    ctx.request_repaint();
    Ok(true)
}
fn char_index(text: &str, byte: usize) -> usize {
    let mut end = byte.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].chars().count()
}
fn layout(
    text: &str,
    span: Option<Range<usize>>,
    size: f32,
    side: usize,
    colors: Palette,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let format = TextFormat {
        font_id: FontId::monospace(size),
        color: colors.text,
        ..Default::default()
    };
    if let Some(span) = span {
        job.append(&text[..span.start], 0.0, format.clone());
        let mut highlight = format.clone();
        highlight.background = if side == 0 {
            colors.removed_inline
        } else {
            colors.added_inline
        };
        job.append(&text[span.clone()], 0.0, highlight);
        job.append(&text[span.end..], 0.0, format);
    } else {
        job.append(text, 0.0, format);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton};

    struct Harness {
        ctx: egui::Context,
        docs: [Document; 2],
        panes: [Pane; 2],
        diff: Option<Comparison>,
    }
    impl Harness {
        fn new(a: &str, b: &str) -> Self {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, true);
            let mut h = Self {
                ctx,
                docs: [Document::new(a), Document::new(b)],
                panes: Default::default(),
                diff: None,
            };
            h.frame(vec![]);
            h.frame(vec![]);
            h
        }
        fn frame(&mut self, events: Vec<Event>) -> Output {
            let mut result = Output::default();
            let _ = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        result = show(
                            ui,
                            &mut self.docs,
                            &mut self.panes,
                            self.diff.as_ref(),
                            Config {
                                id: "test",
                                font_size: 13.0,
                                colors: Palette::new(true),
                                scroll: None,
                                auto_scroll: None,
                            },
                        );
                    });
                },
            );
            result
        }
        fn click(&mut self, side: usize, row: usize) {
            let pos = Pos2::new(
                if side == 0 { 67.0 } else { 565.0 },
                17.0 + row as f32 * 23.0,
            );
            for pressed in [true, false] {
                self.frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
        }
    }
    fn key(key: Key, command: bool, shift: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                ctrl: command,
                command,
                shift,
                ..Modifiers::NONE
            },
        }
    }
    #[test]
    fn space_keeps_the_caret_when_the_pointer_is_below_the_text() {
        for side in 0..2 {
            let mut h = Harness::new("alpha beta", "alpha beta");
            h.click(side, 0);
            h.frame(vec![
                key(Key::Home, false, false),
                key(Key::ArrowRight, false, false),
                key(Key::ArrowRight, false, false),
                key(Key::ArrowRight, false, false),
                Event::PointerMoved(Pos2::new(if side == 0 { 100.0 } else { 600.0 }, 250.0)),
            ]);
            assert_eq!(h.panes[side].editor.head, 3);
            let focus = h.ctx.memory(|m| m.focused());
            h.frame(vec![Event::Text("x".into())]);
            assert_eq!(h.docs[side].content(), "alpxha beta");
            h.frame(vec![key(Key::ArrowLeft, false, false)]);
            h.frame(vec![key(Key::Space, false, false), Event::Text(" ".into())]);
            assert_eq!(h.docs[side].content(), "alp xha beta", "pane {side}");
            assert_eq!(h.panes[side].editor.head, 4);
            assert_eq!(h.ctx.memory(|m| m.focused()), focus);
            assert_eq!(h.docs[1 - side].content(), "alpha beta");
        }
    }

    #[test]
    fn space_replaces_selection_without_clicking_the_pointer_location() {
        for side in 0..2 {
            let mut h = Harness::new("alpha beta", "alpha beta");
            h.click(side, 0);
            h.frame(vec![
                key(Key::Home, false, false),
                key(Key::ArrowRight, false, false),
                key(Key::ArrowRight, false, false),
                key(Key::ArrowRight, false, true),
                key(Key::ArrowRight, false, true),
            ]);
            assert_eq!(h.panes[side].editor.selection(), 2..4);
            h.frame(vec![key(Key::Space, false, false), Event::Text(" ".into())]);
            assert_eq!(h.docs[side].content(), "al a beta", "pane {side}");
            assert_eq!(h.panes[side].editor.head, 3);
            assert_eq!(h.docs[1 - side].content(), "alpha beta");
        }
    }

    #[test]
    fn enter_replaces_selection_and_space_repeat_stays_at_the_caret() {
        for side in 0..2 {
            let mut h = Harness::new("alpha beta", "alpha beta");
            h.click(side, 0);
            h.frame(vec![
                key(Key::Home, false, false),
                key(Key::ArrowRight, false, false),
                key(Key::ArrowRight, false, false),
                key(Key::ArrowRight, false, true),
                key(Key::ArrowRight, false, true),
                Event::PointerMoved(Pos2::new(if side == 0 { 100.0 } else { 600.0 }, 250.0)),
            ]);
            h.frame(vec![key(Key::Enter, false, false)]);
            assert_eq!(h.docs[side].content(), "al\na beta");
            assert_eq!(h.panes[side].editor.head, 3);
            h.frame(vec![key(Key::Z, true, false)]);
            assert_eq!(h.docs[side].content(), "alpha beta");
            h.frame(vec![key(Key::Z, true, true)]);
            assert_eq!(h.docs[side].content(), "al\na beta");
            for repeat in [false, true, true] {
                let mut space = key(Key::Space, false, false);
                if let Event::Key { repeat: value, .. } = &mut space {
                    *value = repeat;
                }
                h.frame(vec![space, Event::Text(" ".into())]);
            }
            assert_eq!(h.docs[side].content(), "al\n   a beta");
            assert_eq!(h.panes[side].editor.head, 6);
            assert_eq!(h.docs[1 - side].content(), "alpha beta");
        }
    }

    #[test]
    fn space_over_an_alignment_gap_does_not_reposition_the_caret() {
        let mut h = Harness::new("alpha beta\nremoved\nlast", "alpha beta\nlast");
        h.diff = Some(flydiff::diff::compare(
            flydiff::diff::Lines::new(h.docs[0].content()),
            flydiff::diff::Lines::new(h.docs[1].content()),
            Default::default(),
        ));
        h.frame(vec![]);
        h.click(1, 0);
        h.frame(vec![
            key(Key::Home, false, false),
            key(Key::ArrowRight, false, false),
            key(Key::ArrowRight, false, false),
            key(Key::ArrowRight, false, false),
            Event::PointerMoved(Pos2::new(600.0, 40.0)),
        ]);
        h.frame(vec![key(Key::Space, false, false), Event::Text(" ".into())]);
        assert_eq!(h.docs[1].content(), "alp ha beta\nlast");
        assert_eq!(h.panes[1].editor.head, 4);
        assert_eq!(h.docs[0].content(), "alpha beta\nremoved\nlast");
    }

    #[test]
    fn click_paste_and_edit_both_splits_with_independent_undo() {
        let mut h = Harness::new("", "");
        h.click(0, 0);
        assert!(h.ctx.wants_keyboard_input());
        assert!(
            h.frame(vec![Event::Paste("left\r\nsecond\r\n".into())])
                .changed
        );
        h.click(1, 0);
        assert!(
            h.frame(vec![Event::Paste("right\nsecond\n".into())])
                .changed
        );
        assert_eq!(h.docs[0].content(), "left\r\nsecond\r\n");
        assert_eq!(h.docs[1].content(), "right\nsecond\n");
        h.frame(vec![
            key(Key::Home, true, false),
            key(Key::End, false, false),
            key(Key::Enter, false, false),
            Event::Text("inserted".into()),
        ]);
        assert_eq!(h.docs[1].content(), "right\ninserted\nsecond\n");
        h.frame(vec![key(Key::Z, true, false)]);
        assert_eq!(h.docs[1].content(), "right\n\nsecond\n");
        h.frame(vec![key(Key::Z, true, true)]);
        assert_eq!(h.docs[1].content(), "right\ninserted\nsecond\n");
        h.frame(vec![
            key(Key::A, true, false),
            Event::Paste("replacement 🙂".into()),
        ]);
        assert_eq!(h.docs[1].content(), "replacement 🙂");
        assert_eq!(h.docs[0].content(), "left\r\nsecond\r\n");
        h.frame(vec![key(Key::Tab, false, false)]);
        assert_eq!(h.docs[1].content(), "replacement 🙂    ");
        h.frame(vec![key(Key::ArrowLeft, false, true), Event::Cut]);
        assert_eq!(h.docs[1].content(), "replacement 🙂   ");
    }
    #[test]
    fn aligned_rows_edit_the_underlying_line_and_ime_commits_once() {
        let mut h = Harness::new("same\nremoved\nlast", "same\nlast");
        h.diff = Some(flydiff::diff::compare(
            flydiff::diff::Lines::new(h.docs[0].content()),
            flydiff::diff::Lines::new(h.docs[1].content()),
            Default::default(),
        ));
        h.frame(vec![]);
        h.click(1, 2);
        h.frame(vec![
            key(Key::Home, false, false),
            Event::Text("EDIT ".into()),
        ]);
        assert_eq!(h.docs[1].content(), "same\nEDIT last");
        h.diff = None; // The app discards alignment immediately after editing.
        h.frame(vec![
            Event::Ime(egui::ImeEvent::Enabled),
            Event::Ime(egui::ImeEvent::Preedit("に".into())),
            Event::Text("に".into()),
        ]);
        assert_eq!(h.docs[1].content(), "same\nEDIT last");
        h.frame(vec![
            Event::Ime(egui::ImeEvent::Commit("日本".into())),
            Event::Ime(egui::ImeEvent::Disabled),
        ]);
        assert_eq!(h.docs[1].content(), "same\nEDIT 日本last");
    }
    #[test]
    fn million_line_typing_keeps_layout_bounded() {
        let text = "unchanged\n".repeat(1_000_000);
        let mut h = Harness::new(&text, &text);
        h.click(0, 0);
        h.frame(vec![key(Key::End, true, false)]);
        let output = h.frame(vec![Event::Text("tail".into())]);
        assert!(output.changed);
        assert!(output.visible_rows < 100);
        assert!(h.docs[0].content().ends_with("\ntail"));
        assert_eq!(h.docs[1].text.len_bytes(), text.len());
    }
    #[test]
    fn paste_on_an_alignment_gap_inserts_at_the_gap() {
        let mut h = Harness::new("same\nremoved\nlast", "same\nlast");
        h.diff = Some(flydiff::diff::compare(
            flydiff::diff::Lines::new(h.docs[0].content()),
            flydiff::diff::Lines::new(h.docs[1].content()),
            Default::default(),
        ));
        h.frame(vec![]);
        h.click(1, 1);
        h.frame(vec![Event::Paste("inserted\n".into())]);
        assert_eq!(h.docs[1].content(), "same\ninserted\nlast");
    }
}
