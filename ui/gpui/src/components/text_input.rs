use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, Global,
    GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, size,
};

use crate::theme::{Palette, TextScale, ThemeMode, TypeScale};

actions!(
    craterun_input,
    [
        Backspace,
        Delete,
        DeleteWordBackward,
        DeleteWordForward,
        Left,
        Right,
        WordLeft,
        WordRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectHome,
        SelectEnd,
        SelectAll,
        SelectWord,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        Undo,
        Redo,
        Indent,
        Outdent,
        SaveShortcut,
    ]
);

#[derive(Debug, Clone, Copy)]
pub struct UiAppearance {
    pub theme: ThemeMode,
    pub scale: TextScale,
}

impl Global for UiAppearance {}

pub fn bind_input_keys(cx: &mut App) {
    cx.bind_keys(input_key_bindings());
}

pub fn input_key_bindings() -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for ctx in [Some("CrateRunTextInput"), Some("CrateRunCodeInput")] {
        bindings.extend([
            KeyBinding::new("backspace", Backspace, ctx),
            KeyBinding::new("delete", Delete, ctx),
            KeyBinding::new("ctrl-backspace", DeleteWordBackward, ctx),
            KeyBinding::new("alt-backspace", DeleteWordBackward, ctx),
            KeyBinding::new("ctrl-delete", DeleteWordForward, ctx),
            KeyBinding::new("alt-delete", DeleteWordForward, ctx),
            KeyBinding::new("left", Left, ctx),
            KeyBinding::new("right", Right, ctx),
            KeyBinding::new("ctrl-left", WordLeft, ctx),
            KeyBinding::new("alt-left", WordLeft, ctx),
            KeyBinding::new("ctrl-right", WordRight, ctx),
            KeyBinding::new("alt-right", WordRight, ctx),
            KeyBinding::new("up", MoveUp, ctx),
            KeyBinding::new("down", MoveDown, ctx),
            KeyBinding::new("shift-left", SelectLeft, ctx),
            KeyBinding::new("shift-right", SelectRight, ctx),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, ctx),
            KeyBinding::new("alt-shift-left", SelectWordLeft, ctx),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, ctx),
            KeyBinding::new("alt-shift-right", SelectWordRight, ctx),
            KeyBinding::new("shift-home", SelectHome, ctx),
            KeyBinding::new("shift-end", SelectEnd, ctx),
            KeyBinding::new("ctrl-a", SelectAll, ctx),
            KeyBinding::new("cmd-a", SelectAll, ctx),
            KeyBinding::new("ctrl-d", SelectWord, ctx),
            KeyBinding::new("cmd-d", SelectWord, ctx),
            KeyBinding::new("ctrl-v", Paste, ctx),
            KeyBinding::new("cmd-v", Paste, ctx),
            KeyBinding::new("ctrl-c", Copy, ctx),
            KeyBinding::new("cmd-c", Copy, ctx),
            KeyBinding::new("ctrl-x", Cut, ctx),
            KeyBinding::new("cmd-x", Cut, ctx),
            KeyBinding::new("ctrl-z", Undo, ctx),
            KeyBinding::new("cmd-z", Undo, ctx),
            KeyBinding::new("ctrl-y", Redo, ctx),
            KeyBinding::new("cmd-y", Redo, ctx),
            KeyBinding::new("ctrl-shift-z", Redo, ctx),
            KeyBinding::new("cmd-shift-z", Redo, ctx),
            KeyBinding::new("ctrl-s", SaveShortcut, ctx),
            KeyBinding::new("cmd-s", SaveShortcut, ctx),
            KeyBinding::new("home", Home, ctx),
            KeyBinding::new("end", End, ctx),
            KeyBinding::new("enter", Submit, ctx),
        ]);
    }
    let code_ctx = Some("CrateRunCodeInput");
    bindings.push(KeyBinding::new("tab", Indent, code_ctx));
    bindings.push(KeyBinding::new("shift-tab", Outdent, code_ctx));
    bindings
}

#[derive(Debug, Clone)]
pub enum TextInputEvent {
    Changed(String),
    Submitted,
    MoveUp,
    MoveDown,
    BackspaceAtStart,
    UndoRequested,
    RedoRequested,
    SaveRequested,
    PasteMultiline(String),
}

#[derive(Debug, Clone)]
struct InputSnapshot {
    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
}

#[derive(Debug, Clone)]
enum SelectionMode {
    Char,
    Word { anchor: Range<usize> },
    Line,
}

const INDENT_SPACES: &str = "    ";
const MAX_UNDO_HISTORY: usize = 200;

pub struct TextInput {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    masked: bool,
    monospace: bool,
    inline: bool,
    code_mode: bool,
    delegate_undo: bool,
    selected_range: Range<usize>,
    selection_reversed: bool,
    selection_mode: SelectionMode,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    pre_edit_cursor: usize,
    undo_stack: Vec<InputSnapshot>,
    redo_stack: Vec<InputSnapshot>,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub fn new(
        placeholder: impl Into<SharedString>,
        masked: bool,
        monospace: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            content: String::new(),
            placeholder: placeholder.into(),
            masked,
            monospace,
            inline: false,
            code_mode: false,
            delegate_undo: false,
            selected_range: 0..0,
            selection_reversed: false,
            selection_mode: SelectionMode::Char,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            pre_edit_cursor: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn with_inline(mut self, inline: bool) -> Self {
        self.inline = inline;
        self
    }

    /// Enables VS Code-style Tab (4-space indent) and Shift+Tab (outdent) inside this input.
    pub fn with_code_mode(mut self, code_mode: bool) -> Self {
        self.code_mode = code_mode;
        self
    }

    /// Delegates Ctrl+Z / Ctrl+Y events to a parent multi-line document editor.
    pub fn with_delegate_undo(mut self, delegate_undo: bool) -> Self {
        self.delegate_undo = delegate_undo;
        self
    }

    pub fn value(&self) -> &str {
        &self.content
    }

    pub fn cursor_byte_offset(&self) -> usize {
        self.cursor_offset()
    }

    pub fn pre_edit_cursor_byte_offset(&self) -> usize {
        self.pre_edit_cursor
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    /// Updates value and cursor without emitting Changed so document undo/redo stays clean.
    pub fn set_value_with_cursor_silent(
        &mut self,
        value: impl Into<String>,
        cursor: usize,
        cx: &mut Context<Self>,
    ) {
        self.content = value.into();
        let pos = self.clamp_boundary(cursor);
        self.selected_range = pos..pos;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.is_selecting = false;
        self.pre_edit_cursor = pos;
        cx.notify();
    }

    pub fn set_value_silent(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let s = value.into();
        let end = s.len();
        self.set_value_with_cursor_silent(s, end, cx);
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.content.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        cx.emit(TextInputEvent::Changed(String::new()));
        cx.notify();
    }

    fn visible_text(&self) -> String {
        if self.masked {
            "*".repeat(self.content.chars().count())
        } else {
            self.content.clone()
        }
    }

    fn snapshot(&self) -> InputSnapshot {
        InputSnapshot {
            content: self.content.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        }
    }

    fn push_undo_snapshot(&mut self) {
        if self.delegate_undo {
            return;
        }
        let snap = self.snapshot();
        if self
            .undo_stack
            .last()
            .is_some_and(|prev| prev.content == snap.content)
        {
            return;
        }
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snap);
        self.redo_stack.clear();
    }

    fn restore_snapshot(&mut self, snap: InputSnapshot, cx: &mut Context<Self>) {
        self.content = snap.content;
        let start = self.clamp_boundary(snap.selected_range.start);
        let end = self.clamp_boundary(snap.selected_range.end);
        self.selected_range = start.min(end)..start.max(end);
        self.selection_reversed = snap.selection_reversed;
        self.marked_range = None;
        cx.emit(TextInputEvent::Changed(self.content.clone()));
        cx.notify();
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.prev_char_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_char_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let target = self.prev_word_boundary(self.cursor_offset());
        self.move_to(target, cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        let target = self.next_word_boundary(self.cursor_offset());
        self.move_to(target, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.prev_char_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_char_boundary(self.cursor_offset()), cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let target = self.prev_word_boundary(self.cursor_offset());
        self.select_to(target, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let target = self.next_word_boundary(self.cursor_offset());
        self.select_to(target, cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_word(&mut self, _: &SelectWord, _: &mut Window, cx: &mut Context<Self>) {
        if self.content.is_empty() {
            return;
        }
        let range = self.word_range_at(self.cursor_offset());
        self.selected_range = range;
        self.selection_reversed = false;
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::MoveUp);
    }

    fn move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::MoveDown);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() && self.selected_range.start == 0 {
            cx.emit(TextInputEvent::BackspaceAtStart);
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.prev_char_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_char_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let target = self.prev_word_boundary(self.cursor_offset());
            if target == self.cursor_offset() && target == 0 {
                cx.emit(TextInputEvent::BackspaceAtStart);
                return;
            }
            self.select_to(target, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_forward(
        &mut self,
        _: &DeleteWordForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let target = self.next_word_boundary(self.cursor_offset());
            self.select_to(target, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, INDENT_SPACES, window, cx);
    }

    fn outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        let remove = if self.content.starts_with('\t') {
            1
        } else {
            self.content
                .bytes()
                .take(INDENT_SPACES.len())
                .take_while(|b| *b == b' ')
                .count()
        };
        if remove == 0 {
            return;
        }
        self.pre_edit_cursor = self.cursor_offset();
        self.push_undo_snapshot();
        self.content.drain(..remove);
        let new_start = self.clamp_boundary(self.selected_range.start.saturating_sub(remove));
        let new_end = self.clamp_boundary(self.selected_range.end.saturating_sub(remove));
        self.selected_range = new_start..new_end;
        self.marked_range = None;
        cx.emit(TextInputEvent::Changed(self.content.clone()));
        cx.notify();
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.delegate_undo {
            cx.emit(TextInputEvent::UndoRequested);
            return;
        }
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.snapshot());
            self.restore_snapshot(prev, cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.delegate_undo {
            cx.emit(TextInputEvent::RedoRequested);
            return;
        }
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.snapshot());
            self.restore_snapshot(next, cx);
        }
    }

    fn save_shortcut(&mut self, _: &SaveShortcut, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::SaveRequested);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            if self.inline && (text.contains('\n') || text.contains('\r')) {
                cx.emit(TextInputEvent::PasteMultiline(text));
                return;
            }
            let cleaned = text.replace(['\r', '\n'], " ");
            self.replace_text_in_range(None, &cleaned, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submitted);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        cx.stop_propagation();
        self.is_selecting = true;
        let idx = self.index_for_mouse_position(event.position);
        if event.click_count >= 3 {
            self.selection_mode = SelectionMode::Line;
            self.selected_range = 0..self.content.len();
            self.selection_reversed = false;
            cx.notify();
        } else if event.click_count == 2 {
            let range = self.word_range_at(idx);
            self.selection_mode = SelectionMode::Word {
                anchor: range.clone(),
            };
            self.selected_range = range;
            self.selection_reversed = false;
            cx.notify();
        } else if event.modifiers.shift {
            self.selection_mode = SelectionMode::Char;
            self.select_to(idx, cx);
        } else {
            self.selection_mode = SelectionMode::Char;
            self.move_to(idx, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.is_selecting = false;
            cx.stop_propagation();
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.update_drag_selection(event, cx);
    }

    fn update_drag_selection(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.is_selecting {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.is_selecting = false;
            return;
        }
        let idx = self.index_for_mouse_position(event.position);
        match self.selection_mode.clone() {
            SelectionMode::Char => self.select_to(idx, cx),
            SelectionMode::Word { anchor } => {
                let current = self.word_range_at(idx);
                if current.start < anchor.start {
                    self.selected_range = current.start..anchor.end;
                    self.selection_reversed = true;
                } else {
                    self.selected_range = anchor.start..current.end.max(anchor.end);
                    self.selection_reversed = false;
                }
                cx.notify();
            }
            SelectionMode::Line => {
                self.selected_range = 0..self.content.len();
                self.selection_reversed = false;
                cx.notify();
            }
        }
    }

    fn end_drag_selection(&mut self) {
        self.is_selecting = false;
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = self.clamp_boundary(offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = self.clamp_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn clamp_boundary(&self, offset: usize) -> usize {
        let mut o = offset.min(self.content.len());
        while o > 0 && !self.content.is_char_boundary(o) {
            o -= 1;
        }
        o
    }

    fn prev_char_boundary(&self, offset: usize) -> usize {
        let o = self.clamp_boundary(offset);
        self.content[..o]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self, offset: usize) -> usize {
        let o = self.clamp_boundary(offset);
        if o >= self.content.len() {
            return self.content.len();
        }
        let ch_len = self.content[o..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(0);
        (o + ch_len).min(self.content.len())
    }

    fn word_range_at(&self, offset: usize) -> Range<usize> {
        if self.content.is_empty() {
            return 0..0;
        }
        let mut o = self.clamp_boundary(offset);
        if o >= self.content.len() {
            o = self.prev_char_boundary(self.content.len());
        }
        let Some(ch) = self.content[o..].chars().next() else {
            return o..o;
        };
        let cls = char_word_class(ch);
        let mut start = o;
        while start > 0 {
            let prev = self.prev_char_boundary(start);
            if self.content[prev..]
                .chars()
                .next()
                .is_some_and(|c| char_word_class(c) == cls)
            {
                start = prev;
            } else {
                break;
            }
        }
        let mut end = self.next_char_boundary(o);
        while end < self.content.len() {
            if self.content[end..]
                .chars()
                .next()
                .is_some_and(|c| char_word_class(c) == cls)
            {
                end = self.next_char_boundary(end);
            } else {
                break;
            }
        }
        start..end
    }

    fn prev_word_boundary(&self, offset: usize) -> usize {
        let mut o = self.clamp_boundary(offset);
        while o > 0 {
            let prev = self.prev_char_boundary(o);
            if self.content[prev..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
            {
                o = prev;
            } else {
                break;
            }
        }
        if o == 0 {
            return 0;
        }
        let prev = self.prev_char_boundary(o);
        let target_cls = self.content[prev..]
            .chars()
            .next()
            .map(char_word_class)
            .unwrap_or(0);
        o = prev;
        while o > 0 {
            let p = self.prev_char_boundary(o);
            if self.content[p..]
                .chars()
                .next()
                .is_some_and(|c| char_word_class(c) == target_cls)
            {
                o = p;
            } else {
                break;
            }
        }
        o
    }

    fn next_word_boundary(&self, offset: usize) -> usize {
        let mut o = self.clamp_boundary(offset);
        let len = self.content.len();
        if o >= len {
            return len;
        }
        let first_cls = self.content[o..]
            .chars()
            .next()
            .map(char_word_class)
            .unwrap_or(0);
        while o < len {
            if self.content[o..]
                .chars()
                .next()
                .is_some_and(|c| char_word_class(c) == first_cls)
            {
                o = self.next_char_boundary(o);
            } else {
                break;
            }
        }
        while o < len {
            if self.content[o..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
            {
                o = self.next_char_boundary(o);
            } else {
                break;
            }
        }
        o
    }

    fn display_offset(&self, byte_offset: usize) -> usize {
        if self.masked {
            self.content[..self.clamp_boundary(byte_offset)]
                .chars()
                .count()
        } else {
            self.clamp_boundary(byte_offset)
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return self.content.len();
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let raw = line.closest_index_for_x(position.x - bounds.left());
        if self.masked {
            self.content
                .char_indices()
                .nth(raw)
                .map(|(i, _)| i)
                .unwrap_or(self.content.len())
        } else {
            self.clamp_boundary(raw)
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        let mut utf8 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

fn char_word_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pre_edit_cursor = self.cursor_offset();
        self.push_undo_snapshot();
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = self.clamp_boundary(range.start);
        let end = self.clamp_boundary(range.end);
        self.content = format!(
            "{}{new_text}{}",
            &self.content[..start],
            &self.content[end..]
        );
        let next = start + new_text.len();
        self.selected_range = next..next;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.emit(TextInputEvent::Changed(self.content.clone()));
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pre_edit_cursor = self.cursor_offset();
        self.push_undo_snapshot();
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let start = self.clamp_boundary(range.start);
        let end = self.clamp_boundary(range.end);
        self.content = format!(
            "{}{new_text}{}",
            &self.content[..start],
            &self.content[end..]
        );
        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(start..start + new_text.len());
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .map(|r| (r.start + start)..(r.end + start))
            .unwrap_or_else(|| (start + new_text.len())..(start + new_text.len()));
        cx.emit(TextInputEvent::Changed(self.content.clone()));
        cx.notify();
    }

    /// Reports cursor screen bounds so OS IME candidate windows anchor accurately (Gate G4).
    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let d_start = self.display_offset(range.start);
        let d_end = self.display_offset(range.end);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(d_start), bounds.top()),
            point(bounds.left() + line.x_for_index(d_end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_pt = self.last_bounds?.localize(&pt)?;
        let line = self.last_layout.as_ref()?;
        let idx = line.index_for_x(pt.x - line_pt.x)?;
        Some(self.offset_to_utf16(self.clamp_boundary(idx)))
    }
}

struct TextInputElement {
    input: Entity<TextInput>,
    pal: Palette,
}

struct InputPrepaint {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextInputElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextInputElement {
    type RequestLayoutState = ();
    type PrepaintState = InputPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            flex_basis: px(0.0).into(),
            ..Default::default()
        };
        style.min_size.width = px(0.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let style = window.text_style();
        let visible = input.visible_text();
        let is_empty = visible.is_empty();
        let display_text: SharedString = if is_empty {
            input.placeholder.clone()
        } else {
            SharedString::from(visible)
        };
        let text_color = if is_empty {
            self.pal.text_muted.into()
        } else {
            self.pal.text_primary.into()
        };

        let base_run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let runs = if !is_empty && !input.masked {
            if let Some(marked) = input.marked_range.as_ref() {
                let start = marked.start.min(display_text.len());
                let end = marked.end.min(display_text.len());
                vec![
                    TextRun {
                        len: start,
                        ..base_run.clone()
                    },
                    TextRun {
                        len: end.saturating_sub(start),
                        underline: Some(UnderlineStyle {
                            color: Some(self.pal.sandbox.into()),
                            thickness: px(1.5),
                            wavy: false,
                        }),
                        ..base_run.clone()
                    },
                    TextRun {
                        len: display_text.len().saturating_sub(end),
                        ..base_run
                    },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            } else {
                vec![base_run]
            }
        } else {
            vec![base_run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_d = if is_empty {
            0
        } else {
            input.display_offset(input.cursor_offset())
        };
        let sel_start = input.display_offset(input.selected_range.start);
        let sel_end = input.display_offset(input.selected_range.end);

        let (selection, cursor) = if input.selected_range.is_empty() || is_empty {
            let cx_pos = line.x_for_index(cursor_d);
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cx_pos, bounds.top()),
                        size(px(2.0), bounds.bottom() - bounds.top()),
                    ),
                    self.pal.focus_ring,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(bounds.left() + line.x_for_index(sel_start), bounds.top()),
                        point(bounds.left() + line.x_for_index(sel_end), bounds.bottom()),
                    ),
                    self.pal.sandbox_border,
                )),
                None,
            )
        };

        InputPrepaint {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(sel) = prepaint.selection.take() {
            window.paint_quad(sel);
        }
        if let Some(line) = prepaint.line.take() {
            let _ = line.paint(bounds.origin, window.line_height(), window, cx);
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
            self.input.update(cx, |inp, _| {
                inp.last_layout = Some(line);
                inp.last_bounds = Some(bounds);
            });
        }
        // Keep drag selection responsive when the pointer moves outside the 1-line hitbox.
        if self.input.read(cx).is_selecting {
            let input_move = self.input.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && !bounds.contains(&event.position) {
                    input_move.update(cx, |inp, cx| inp.update_drag_selection(event, cx));
                }
            });
            let input_up = self.input.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    input_up.update(cx, |inp, _| inp.end_drag_selection());
                }
            });
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let appearance = cx
            .try_global::<UiAppearance>()
            .copied()
            .unwrap_or(UiAppearance {
                theme: ThemeMode::Dark,
                scale: TextScale::Normal,
            });
        let pal = Palette::for_mode(appearance.theme);
        let ty = TypeScale::for_scale(appearance.scale);
        let focused = self.focus_handle.is_focused(window);
        let (font_px, lh) = if self.inline {
            (ty.meta, (ty.meta * 1.35).max(18.0))
        } else {
            (ty.body, (ty.body * 1.45).max(20.0))
        };

        let mut el = if self.inline {
            div()
                .flex()
                .items_center()
                .w_full()
                .min_w_0()
                .min_h(px(24.0))
                .px_1()
                .py_0()
                .rounded(px(3.0))
                .bg(pal.surface_hover)
                .border_1()
                .border_color(if focused { pal.focus_ring } else { pal.divider })
        } else {
            div()
                .flex()
                .items_center()
                .min_w_0()
                .min_h(px(40.0))
                .px_3()
                .py_1()
                .rounded(px(6.0))
                .bg(pal.bg)
                .border(px(if focused { 2.0 } else { 1.0 }))
                .border_color(if focused {
                    pal.focus_ring
                } else {
                    pal.border_control
                })
                .when(!focused, |d| {
                    d.hover(move |s| s.border_color(pal.text_secondary))
                })
        };

        let key_ctx = if self.code_mode {
            "CrateRunCodeInput"
        } else {
            "CrateRunTextInput"
        };

        el = el
            .text_color(pal.text_primary)
            .text_size(px(font_px))
            .line_height(px(lh))
            .key_context(key_ctx)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::select_word))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::save_shortcut))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .overflow_hidden()
            .child(TextInputElement {
                input: cx.entity(),
                pal,
            });

        if self.monospace {
            el = el.font_family("IBM Plex Mono");
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use gpui::{KeyContext, Keymap, Keystroke};

    use super::*;
    use crate::app_state::{CopySelection, EditorRedo, EditorUndo, FocusNext, app_key_bindings};

    #[test]
    fn code_input_keybindings_override_app_defaults() {
        let mut keymap = Keymap::default();
        keymap.add_bindings(app_key_bindings());
        keymap.add_bindings(input_key_bindings());

        let app_ctx = [KeyContext::parse("CrateRunApp").unwrap()];
        let form_ctx = [
            KeyContext::parse("CrateRunApp").unwrap(),
            KeyContext::parse("CrateRunTextInput").unwrap(),
        ];
        let code_ctx = [
            KeyContext::parse("CrateRunApp").unwrap(),
            KeyContext::parse("CrateRunCodeInput").unwrap(),
        ];

        let tab = [Keystroke::parse("tab").unwrap()];
        let shift_tab = [Keystroke::parse("shift-tab").unwrap()];
        let ctrl_c = [Keystroke::parse("ctrl-c").unwrap()];
        let ctrl_z = [Keystroke::parse("ctrl-z").unwrap()];
        let ctrl_y = [Keystroke::parse("ctrl-y").unwrap()];

        // Tab indents in code editors, but moves focus in normal form inputs.
        let (code_tab, _) = keymap.bindings_for_input(&tab, &code_ctx);
        assert!(code_tab[0].action().partial_eq(&Indent));
        let (code_shift_tab, _) = keymap.bindings_for_input(&shift_tab, &code_ctx);
        assert!(code_shift_tab[0].action().partial_eq(&Outdent));
        let (form_tab, _) = keymap.bindings_for_input(&tab, &form_ctx);
        assert!(form_tab[0].action().partial_eq(&FocusNext));

        // Ctrl+C/Z/Y target TextInput when an input is focused and app handlers at root.
        let (code_copy, _) = keymap.bindings_for_input(&ctrl_c, &code_ctx);
        assert!(code_copy[0].action().partial_eq(&Copy));
        let (app_copy, _) = keymap.bindings_for_input(&ctrl_c, &app_ctx);
        assert!(app_copy[0].action().partial_eq(&CopySelection));

        let (form_undo, _) = keymap.bindings_for_input(&ctrl_z, &form_ctx);
        assert!(form_undo[0].action().partial_eq(&Undo));
        let (app_undo, _) = keymap.bindings_for_input(&ctrl_z, &app_ctx);
        assert!(app_undo[0].action().partial_eq(&EditorUndo));

        let (code_redo, _) = keymap.bindings_for_input(&ctrl_y, &code_ctx);
        assert!(code_redo[0].action().partial_eq(&Redo));
        let (app_redo, _) = keymap.bindings_for_input(&ctrl_y, &app_ctx);
        assert!(app_redo[0].action().partial_eq(&EditorRedo));
    }

    #[test]
    fn char_word_class_separates_identifiers_whitespace_and_punctuation() {
        assert_eq!(char_word_class(' '), 0);
        assert_eq!(char_word_class('\t'), 0);
        assert_eq!(char_word_class('a'), 1);
        assert_eq!(char_word_class('_'), 1);
        assert_eq!(char_word_class('9'), 1);
        assert_eq!(char_word_class('.'), 2);
        assert_eq!(char_word_class('='), 2);
    }
}
