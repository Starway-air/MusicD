//! Lightweight VS Code-style syntax-highlighted code editor & read-only code viewer
//! built directly on GPUI with zero external grammar crates.

use crate::ui;
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font,
    FontStyle, FontWeight, GlobalElementId, HighlightStyle, Hsla, InspectorElementId, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render,
    ScrollDelta, ScrollEvent, ShapedLine, SharedString, Size, Style, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, rgb, rgba,
    size,
};
use gpui_component::{
    input::{InputEvent, InputState},
    scroll::{ScrollHandleOffsetable, Scrollbar},
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::atomic::Ordering,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeEditorEvent {
    Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenKind {
    Keyword,
    Declaration,
    TypeOrBuiltin,
    Function,
    Property,
    String,
    Escape,
    Number,
    Comment,
    DocTag,
    Operator,
    Bracket(u8),
}

impl TokenKind {
    fn style(self, dark: bool) -> HighlightStyle {
        let color: Hsla = match (self, dark) {
            (Self::Keyword, false) => rgb(0xaf00db).into(),
            (Self::Keyword, true) => rgb(0xc586c0).into(),
            (Self::Declaration, false) => rgb(0x0000ff).into(),
            (Self::Declaration, true) => rgb(0x569cd6).into(),
            (Self::TypeOrBuiltin, false) => rgb(0x267f99).into(),
            (Self::TypeOrBuiltin, true) => rgb(0x4ec9b0).into(),
            (Self::Function, false) => rgb(0x795e26).into(),
            (Self::Function, true) => rgb(0xdcdcaa).into(),
            (Self::Property, false) => rgb(0x001080).into(),
            (Self::Property, true) => rgb(0x9cdcfe).into(),
            (Self::String, false) => rgb(0xa31515).into(),
            (Self::String, true) => rgb(0xce9178).into(),
            (Self::Escape, false) => rgb(0xee0000).into(),
            (Self::Escape, true) => rgb(0xd7ba7d).into(),
            (Self::Number, false) => rgb(0x098658).into(),
            (Self::Number, true) => rgb(0xb5cea8).into(),
            (Self::Comment, false) => rgb(0x008000).into(),
            (Self::Comment, true) => rgb(0x6a9955).into(),
            (Self::DocTag, false) => rgb(0x0451a5).into(),
            (Self::DocTag, true) => rgb(0x569cd6).into(),
            (Self::Operator, false) => rgb(0x4b5563).into(),
            (Self::Operator, true) => rgb(0xd4d4d4).into(),
            (Self::Bracket(0), false) => rgb(0x0431fa).into(),
            (Self::Bracket(1), false) => rgb(0x319331).into(),
            (Self::Bracket(_), false) => rgb(0x7b3814).into(),
            (Self::Bracket(0), true) => rgb(0xffd700).into(),
            (Self::Bracket(1), true) => rgb(0xda70d6).into(),
            (Self::Bracket(_), true) => rgb(0x179fff).into(),
        };
        let mut style = HighlightStyle {
            color: Some(color),
            ..Default::default()
        };
        if matches!(self, Self::Comment) {
            style.font_style = Some(FontStyle::Italic);
        }
        if matches!(self, Self::DocTag) {
            style.font_weight = Some(FontWeight::SEMIBOLD);
        }
        style
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LangFamily {
    JavaScript,
    Json,
    GenericCode,
    Plain,
}

impl LangFamily {
    fn from_lang(lang: &str) -> Self {
        match lang.trim().to_ascii_lowercase().as_str() {
            "javascript" | "js" | "mjs" | "cjs" | "jsx" | "typescript" | "ts" | "tsx" => {
                Self::JavaScript
            }
            "json" | "jsonc" => Self::Json,
            "" | "text" | "plain" | "txt" => Self::Plain,
            _ => Self::GenericCode,
        }
    }
}

const JS_CONTROL_KEYWORDS: &[&str] = &[
    "async", "await", "break", "case", "catch", "continue", "default", "do", "else", "export",
    "finally", "for", "from", "if", "import", "return", "switch", "throw", "try", "while", "with",
    "yield",
];

const JS_DECL_KEYWORDS: &[&str] = &[
    "as",
    "class",
    "const",
    "debugger",
    "delete",
    "extends",
    "function",
    "get",
    "in",
    "instanceof",
    "let",
    "new",
    "of",
    "set",
    "static",
    "super",
    "this",
    "typeof",
    "var",
    "void",
    "true",
    "false",
    "null",
    "undefined",
    "NaN",
    "Infinity",
];

const JS_BUILTINS: &[&str] = &[
    "ctx",
    "item",
    "input",
    "console",
    "JSON",
    "Math",
    "Object",
    "Array",
    "Promise",
    "RegExp",
    "Error",
    "TypeError",
    "Date",
    "Map",
    "Set",
    "String",
    "Number",
    "Boolean",
    "globalThis",
    "parseInt",
    "parseFloat",
    "encodeURIComponent",
    "decodeURIComponent",
];

const GENERIC_KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "for", "while", "loop", "if",
    "else", "match", "return", "use", "mod", "const", "static", "async", "await", "def", "class",
    "import", "from", "try", "except", "finally", "with", "as", "in", "and", "or", "not", "true",
    "false", "None", "True", "False", "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE",
    "JOIN", "ORDER", "BY", "GROUP", "LIMIT", "echo", "export", "local", "then", "fi", "done",
];

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn push_comment_with_tags(
    line: &str,
    range: Range<usize>,
    dark: bool,
    out: &mut Vec<(Range<usize>, HighlightStyle)>,
) {
    let slice = &line[range.clone()];
    let bytes = slice.as_bytes();
    let mut pos = 0;
    let mut seg_start = 0;
    while pos < bytes.len() {
        if bytes[pos] == b'@'
            && (pos == 0 || !is_ident_cont(bytes[pos - 1]))
            && pos + 1 < bytes.len()
            && bytes[pos + 1].is_ascii_alphabetic()
        {
            if pos > seg_start {
                out.push((
                    (range.start + seg_start)..(range.start + pos),
                    TokenKind::Comment.style(dark),
                ));
            }
            let tag_start = pos;
            pos += 1;
            while pos < bytes.len()
                && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'-' || bytes[pos] == b'_')
            {
                pos += 1;
            }
            out.push((
                (range.start + tag_start)..(range.start + pos),
                TokenKind::DocTag.style(dark),
            ));
            seg_start = pos;
        } else {
            pos += 1;
        }
    }
    if seg_start < bytes.len() {
        out.push((
            (range.start + seg_start)..range.end,
            TokenKind::Comment.style(dark),
        ));
    }
}

/// Tokenizes a source document into per-line syntax highlight spans.
pub fn highlight_document(
    lang: &str,
    text: &str,
    dark: bool,
) -> Vec<Vec<(Range<usize>, HighlightStyle)>> {
    let family = LangFamily::from_lang(lang);
    let lines: Vec<&str> = if text.is_empty() {
        vec![""]
    } else {
        text.split('\n').collect()
    };
    if family == LangFamily::Plain {
        return vec![Vec::new(); lines.len()];
    }

    let mut result = Vec::with_capacity(lines.len());
    let mut in_block_comment = false;
    let mut in_template_str = false;
    let mut bracket_depth: usize = 0;

    for line in lines {
        let mut spans = Vec::new();
        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut after_dot = false;
        let mut after_fn_kw = false;

        while i < len {
            if in_block_comment {
                let start = i;
                if let Some(rel) = line[i..].find("*/") {
                    i += rel + 2;
                    in_block_comment = false;
                    push_comment_with_tags(line, start..i, dark, &mut spans);
                } else {
                    push_comment_with_tags(line, start..len, dark, &mut spans);
                    i = len;
                }
                continue;
            }

            if in_template_str {
                let mut seg = i;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        if i > seg {
                            spans.push((seg..i, TokenKind::String.style(dark)));
                        }
                        let esc_end = next_char_offset(line, i + 1);
                        spans.push((i..esc_end, TokenKind::Escape.style(dark)));
                        i = esc_end;
                        seg = i;
                        continue;
                    }
                    if bytes[i] == b'`' {
                        i += 1;
                        in_template_str = false;
                        if i > seg {
                            spans.push((seg..i, TokenKind::String.style(dark)));
                        }
                        seg = i;
                        break;
                    }
                    if bytes[i] == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
                        if i > seg {
                            spans.push((seg..i, TokenKind::String.style(dark)));
                        }
                        spans.push((i..(i + 2), TokenKind::Declaration.style(dark)));
                        i += 2;
                        let mut depth = 1usize;
                        let expr_start = i;
                        while i < len && depth > 0 {
                            match bytes[i] {
                                b'{' => depth += 1,
                                b'}' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            i += 1;
                        }
                        if i > expr_start {
                            let inner =
                                highlight_document("javascript", &line[expr_start..i], dark);
                            if let Some(inner_spans) = inner.into_iter().next() {
                                for (r, st) in inner_spans {
                                    spans.push(((expr_start + r.start)..(expr_start + r.end), st));
                                }
                            }
                        }
                        if i < len && bytes[i] == b'}' {
                            spans.push((i..(i + 1), TokenKind::Declaration.style(dark)));
                            i += 1;
                        }
                        seg = i;
                        continue;
                    }
                    i = next_char_offset(line, i);
                }
                if in_template_str && seg < len {
                    spans.push((seg..len, TokenKind::String.style(dark)));
                }
                continue;
            }

            let b = bytes[i];

            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }

            // Line comments (// or # for generic/shell/python)
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                push_comment_with_tags(line, i..len, dark, &mut spans);
                break;
            }
            if family == LangFamily::GenericCode && b == b'#' {
                spans.push((i..len, TokenKind::Comment.style(dark)));
                break;
            }
            // Block comments /* ... */
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                let start = i;
                i += 2;
                if let Some(rel) = line[i..].find("*/") {
                    i += rel + 2;
                    push_comment_with_tags(line, start..i, dark, &mut spans);
                } else {
                    in_block_comment = true;
                    push_comment_with_tags(line, start..len, dark, &mut spans);
                    i = len;
                }
                continue;
            }

            // Template strings `...`
            if family == LangFamily::JavaScript && b == b'`' {
                let start = i;
                i += 1;
                in_template_str = true;
                spans.push((start..i, TokenKind::String.style(dark)));
                after_dot = false;
                after_fn_kw = false;
                continue;
            }

            // Quoted strings "..." or '...'
            if b == b'"' || (family != LangFamily::Json && b == b'\'') {
                let quote = b;
                let str_start = i;
                i += 1;
                let mut seg = str_start;
                let mut local_spans = Vec::new();
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        if i > seg {
                            local_spans.push((seg..i, TokenKind::String.style(dark)));
                        }
                        let esc_end = next_char_offset(line, i + 1);
                        local_spans.push((i..esc_end, TokenKind::Escape.style(dark)));
                        i = esc_end;
                        seg = i;
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i = next_char_offset(line, i);
                }
                if i > seg {
                    local_spans.push((seg..i, TokenKind::String.style(dark)));
                }
                // JSON object key check: "key":
                let is_json_key = if family == LangFamily::Json && quote == b'"' {
                    let rest = line[i..].trim_start();
                    rest.starts_with(':')
                } else {
                    false
                };
                if is_json_key {
                    spans.push((str_start..i, TokenKind::Property.style(dark)));
                } else {
                    spans.extend(local_spans);
                }
                after_dot = false;
                after_fn_kw = false;
                continue;
            }

            // Numbers
            if b.is_ascii_digit()
                || (b == b'-'
                    && family == LangFamily::Json
                    && i + 1 < len
                    && bytes[i + 1].is_ascii_digit())
            {
                let start = i;
                i += 1;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric()
                        || bytes[i] == b'.'
                        || bytes[i] == b'_'
                        || ((bytes[i] == b'+' || bytes[i] == b'-')
                            && matches!(bytes[i - 1], b'e' | b'E')))
                {
                    i += 1;
                }
                spans.push((start..i, TokenKind::Number.style(dark)));
                after_dot = false;
                after_fn_kw = false;
                continue;
            }

            // Identifiers / Keywords / Functions / Properties
            if is_ident_start(b) {
                let start = i;
                i += 1;
                while i < len && is_ident_cont(bytes[i]) {
                    i += 1;
                }
                let word = &line[start..i];
                let rest = line[i..].trim_start();
                let next_is_call = rest.starts_with('(');
                let next_is_colon = rest.starts_with(':') && !rest.starts_with("::");

                let token = match family {
                    LangFamily::Json => match word {
                        "true" | "false" | "null" => Some(TokenKind::Declaration),
                        _ => None,
                    },
                    LangFamily::JavaScript => {
                        if after_fn_kw {
                            Some(TokenKind::Function)
                        } else if after_dot {
                            if next_is_call {
                                Some(TokenKind::Function)
                            } else {
                                Some(TokenKind::Property)
                            }
                        } else if JS_CONTROL_KEYWORDS.contains(&word) {
                            Some(TokenKind::Keyword)
                        } else if JS_DECL_KEYWORDS.contains(&word) {
                            Some(TokenKind::Declaration)
                        } else if JS_BUILTINS.contains(&word) {
                            Some(TokenKind::TypeOrBuiltin)
                        } else if next_is_call {
                            Some(TokenKind::Function)
                        } else if next_is_colon {
                            Some(TokenKind::Property)
                        } else if word.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                            Some(TokenKind::TypeOrBuiltin)
                        } else {
                            None
                        }
                    }
                    LangFamily::GenericCode => {
                        if GENERIC_KEYWORDS.contains(&word) {
                            Some(TokenKind::Keyword)
                        } else if next_is_call {
                            Some(TokenKind::Function)
                        } else if word.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                            Some(TokenKind::TypeOrBuiltin)
                        } else {
                            None
                        }
                    }
                    LangFamily::Plain => None,
                };
                if let Some(kind) = token {
                    spans.push((start..i, kind.style(dark)));
                }
                after_fn_kw = family == LangFamily::JavaScript && word == "function";
                after_dot = false;
                continue;
            }

            // Brackets with rainbow nesting depth
            match b {
                b'(' | b'[' | b'{' => {
                    let level = (bracket_depth % 3) as u8;
                    bracket_depth = bracket_depth.saturating_add(1);
                    spans.push((i..(i + 1), TokenKind::Bracket(level).style(dark)));
                    i += 1;
                    after_dot = false;
                    after_fn_kw = false;
                    continue;
                }
                b')' | b']' | b'}' => {
                    bracket_depth = bracket_depth.saturating_sub(1);
                    let level = (bracket_depth % 3) as u8;
                    spans.push((i..(i + 1), TokenKind::Bracket(level).style(dark)));
                    i += 1;
                    after_dot = false;
                    after_fn_kw = false;
                    continue;
                }
                b'.' => {
                    after_dot = true;
                    after_fn_kw = false;
                    i += 1;
                    continue;
                }
                b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|'
                | b'^' | b'~' | b'?' | b':' => {
                    let start = i;
                    i += 1;
                    while i < len
                        && matches!(
                            bytes[i],
                            b'=' | b'>' | b'&' | b'|' | b'?' | b'+' | b'-' | b'*'
                        )
                    {
                        i += 1;
                    }
                    spans.push((start..i, TokenKind::Operator.style(dark)));
                    after_dot = false;
                    after_fn_kw = false;
                    continue;
                }
                _ => {
                    after_dot = false;
                    after_fn_kw = false;
                    // Advance one full UTF-8 character safely
                    let ch_len = line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                    i += ch_len;
                }
            }
        }

        result.push(spans);
    }

    result
}

fn line_text_runs(
    line: &str,
    highlights: &[(Range<usize>, HighlightStyle)],
    base_font: &Font,
    base_color: Hsla,
    marked_in_line: Option<Range<usize>>,
) -> Vec<TextRun> {
    if line.is_empty() {
        return Vec::new();
    }
    let len = line.len();
    let mut runs = Vec::new();
    let mut cursor = 0usize;

    let push_run =
        |runs: &mut Vec<TextRun>, start: usize, end: usize, style: Option<&HighlightStyle>| {
            if end <= start {
                return;
            }
            let mut font = base_font.clone();
            let mut color = base_color;
            if let Some(st) = style {
                if let Some(c) = st.color {
                    color = c;
                }
                if let Some(w) = st.font_weight {
                    font.weight = w;
                }
                if let Some(fs) = st.font_style {
                    font.style = fs;
                }
            }
            let underline = marked_in_line.as_ref().and_then(|mr| {
                if start < mr.end && end > mr.start {
                    Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(base_color),
                        wavy: false,
                    })
                } else {
                    None
                }
            });
            runs.push(TextRun {
                len: end - start,
                font,
                color,
                background_color: None,
                underline,
                strikethrough: None,
            });
        };

    for (range, st) in highlights {
        let s = range.start.min(len);
        let e = range.end.min(len);
        if e <= s || e <= cursor {
            continue;
        }
        let s = s.max(cursor);
        if s > cursor {
            push_run(&mut runs, cursor, s, None);
        }
        push_run(&mut runs, s, e, Some(st));
        cursor = e;
    }
    if cursor < len {
        push_run(&mut runs, cursor, len, None);
    }
    runs
}

#[derive(Clone, Copy, Default)]
struct CodeScrollInner {
    offset: Point<Pixels>,
    content_size: Size<Pixels>,
    viewport_size: Size<Pixels>,
}

#[derive(Clone, Default)]
struct CodeScrollHandle(Rc<Cell<CodeScrollInner>>);

impl CodeScrollHandle {
    fn offset(&self) -> Point<Pixels> {
        self.0.get().offset
    }

    fn set_clamped(&self, mut offset: Point<Pixels>) {
        let mut inner = self.0.get();
        let max_x = (inner.content_size.width - inner.viewport_size.width).max(px(0.));
        let max_y = (inner.content_size.height - inner.viewport_size.height).max(px(0.));
        offset.x = offset.x.clamp(-max_x, px(0.));
        offset.y = offset.y.clamp(-max_y, px(0.));
        inner.offset = offset;
        self.0.set(inner);
    }

    fn update_metrics(&self, viewport: Size<Pixels>, content: Size<Pixels>) {
        let mut inner = self.0.get();
        inner.viewport_size = viewport;
        inner.content_size = content;
        let max_x = (content.width - viewport.width).max(px(0.));
        let max_y = (content.height - viewport.height).max(px(0.));
        inner.offset.x = inner.offset.x.clamp(-max_x, px(0.));
        inner.offset.y = inner.offset.y.clamp(-max_y, px(0.));
        self.0.set(inner);
    }

    fn max_x(&self) -> Pixels {
        let inner = self.0.get();
        (inner.content_size.width - inner.viewport_size.width).max(px(0.))
    }

    fn max_y(&self) -> Pixels {
        let inner = self.0.get();
        (inner.content_size.height - inner.viewport_size.height).max(px(0.))
    }
}

impl ScrollHandleOffsetable for CodeScrollHandle {
    fn offset(&self) -> Point<Pixels> {
        self.0.get().offset
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_clamped(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        self.0.get().content_size
    }
}

impl gpui_component::scroll::ScrollbarHandle for CodeScrollHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.0.get().viewport_size)
    }

    fn offset(&self) -> Point<Pixels> {
        self.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.set_clamped(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        self.0.get().content_size
    }
}

#[derive(Default)]
struct EditorLayoutCache {
    bounds: Bounds<Pixels>,
    gutter_w: Pixels,
    line_height: Pixels,
    pad_top: Pixels,
    pad_left: Pixels,
    line_starts: Vec<usize>,
    shaped_lines: Vec<ShapedLine>,
}

pub struct CodeEditorState {
    focus_handle: FocusHandle,
    language: SharedString,
    placeholder: SharedString,
    read_only: bool,
    show_line_numbers: bool,
    font_size_px: f32,
    text: String,
    rev: u64,
    cursor: usize,
    anchor: usize,
    marked_range: Option<Range<usize>>,
    pre_ime_snapshot: Option<(String, usize, usize)>,
    preferred_x: Option<Pixels>,
    undo_stack: Vec<(String, usize, usize)>,
    redo_stack: Vec<(String, usize, usize)>,
    scroll_handle: CodeScrollHandle,
    last_scrollbar_flags: Cell<(bool, bool)>,
    dragging: bool,
    layout_cache: Rc<RefCell<EditorLayoutCache>>,
    cached_rev: u64,
    cached_dark: bool,
    cached_lang: SharedString,
    cached_highlights: Vec<Vec<(Range<usize>, HighlightStyle)>>,
    find_open: bool,
    find_input: Option<Entity<InputState>>,
    find_matches: Vec<Range<usize>>,
    find_active: Option<usize>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<CodeEditorEvent> for CodeEditorState {}

impl Focusable for CodeEditorState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl CodeEditorState {
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        let sel = self.selection_range();
        if let Some(input) = &self.find_input {
            if !sel.is_empty() && !self.text[sel.clone()].contains('\n') {
                let q = self.text[sel].to_owned();
                input.update(cx, |inp, cx| inp.set_value(q, window, cx));
            }
            input.update(cx, |inp, cx| inp.focus(window, cx));
        }
        self.recompute_find_matches(cx);
        cx.notify();
    }

    pub fn new(
        language: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("查找内容…"));
        let sub = cx.subscribe_in(&find_input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                this.recompute_find_matches(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.jump_find_match(1, cx);
                cx.notify();
            }
            _ => {}
        });
        Self {
            focus_handle: cx.focus_handle(),
            language: language.into(),
            placeholder: SharedString::default(),
            read_only: false,
            show_line_numbers: true,
            font_size_px: 12.5,
            text: String::new(),
            rev: 1,
            cursor: 0,
            anchor: 0,
            marked_range: None,
            pre_ime_snapshot: None,
            preferred_x: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll_handle: CodeScrollHandle::default(),
            last_scrollbar_flags: Cell::new((false, false)),
            dragging: false,
            layout_cache: Rc::new(RefCell::new(EditorLayoutCache::default())),
            cached_rev: 0,
            cached_dark: false,
            cached_lang: SharedString::default(),
            cached_highlights: Vec::new(),
            find_open: false,
            find_input: Some(find_input),
            find_matches: Vec::new(),
            find_active: None,
            _subscriptions: vec![sub],
        }
    }

    pub fn new_read_only(
        language: impl Into<SharedString>,
        text: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let normalized = text.into().replace("\r\n", "\n").replace('\r', "\n");
        Self {
            focus_handle: cx.focus_handle(),
            language: language.into(),
            placeholder: SharedString::default(),
            read_only: true,
            show_line_numbers: false,
            font_size_px: 11.5,
            text: normalized,
            rev: 1,
            cursor: 0,
            anchor: 0,
            marked_range: None,
            pre_ime_snapshot: None,
            preferred_x: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll_handle: CodeScrollHandle::default(),
            last_scrollbar_flags: Cell::new((false, false)),
            dragging: false,
            layout_cache: Rc::new(RefCell::new(EditorLayoutCache::default())),
            cached_rev: 0,
            cached_dark: false,
            cached_lang: SharedString::default(),
            cached_highlights: Vec::new(),
            find_open: false,
            find_input: None,
            find_matches: Vec::new(),
            find_active: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn insert_snippet(&mut self, snippet: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let insert_pos = if let Some(ret_idx) = self.text.rfind("\n  return ") {
            ret_idx
        } else if let Some(ret_idx) = self.text.rfind("\n    return ") {
            ret_idx
        } else if let Some(brace_idx) = self.text.rfind('}') {
            brace_idx
        } else {
            self.text.len()
        };
        let pos = clamp_char_boundary(&self.text, insert_pos);
        self.apply_edit(pos..pos, snippet, cx);
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn value(&self) -> SharedString {
        SharedString::from(self.text.clone())
    }

    pub fn set_value(
        &mut self,
        value: impl Into<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let normalized = value.into().replace("\r\n", "\n").replace('\r', "\n");
        if self.text == normalized {
            return;
        }
        self.text = normalized;
        self.rev = self.rev.wrapping_add(1);
        self.cursor = self.cursor.min(self.text.len());
        self.cursor = clamp_char_boundary(&self.text, self.cursor);
        self.anchor = self.cursor;
        self.marked_range = None;
        self.preferred_x = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        if self.find_open {
            self.recompute_find_matches(cx);
        }
        cx.notify();
    }

    pub fn sync_read_only_content(&mut self, language: &str, text: &str, cx: &mut Context<Self>) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lang_changed = self.language.as_ref() != language;
        let text_changed = self.text != normalized;
        if !lang_changed && !text_changed {
            return;
        }
        if lang_changed {
            self.language = SharedString::from(language.to_owned());
        }
        if text_changed {
            self.text = normalized;
            self.rev = self.rev.wrapping_add(1);
            self.cursor = 0;
            self.anchor = 0;
        }
        cx.notify();
    }

    pub fn cursor_line_col(&self) -> (usize, usize) {
        let pos = clamp_char_boundary(&self.text, self.cursor);
        let prefix = &self.text[..pos];
        let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
        let col = prefix
            .rsplit('\n')
            .next()
            .map(|s| s.chars().count())
            .unwrap_or(0)
            + 1;
        (line, col)
    }

    pub fn line_count(&self) -> usize {
        self.text.split('\n').count().max(1)
    }

    fn selection_range(&self) -> Range<usize> {
        let a = clamp_char_boundary(&self.text, self.anchor);
        let b = clamp_char_boundary(&self.text, self.cursor);
        if a <= b { a..b } else { b..a }
    }

    fn ensure_highlights(&mut self, dark: bool) {
        if self.cached_rev == self.rev
            && self.cached_dark == dark
            && self.cached_lang == self.language
        {
            return;
        }
        self.cached_highlights = highlight_document(&self.language, &self.text, dark);
        self.cached_rev = self.rev;
        self.cached_dark = dark;
        self.cached_lang = self.language.clone();
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 120 {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.text.clone(), self.cursor, self.anchor));
        self.redo_stack.clear();
    }

    fn apply_edit(&mut self, range: Range<usize>, replacement: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let start = clamp_char_boundary(&self.text, range.start);
        let end = clamp_char_boundary(&self.text, range.end).max(start);
        let clean = replacement.replace("\r\n", "\n").replace('\r', "\n");
        if let Some(pre) = self.pre_ime_snapshot.take() {
            if self.undo_stack.len() >= 120 {
                self.undo_stack.remove(0);
            }
            self.undo_stack.push(pre);
            self.redo_stack.clear();
        } else {
            self.push_undo();
        }
        self.text.replace_range(start..end, &clean);
        self.rev = self.rev.wrapping_add(1);
        let next = start + clean.len();
        self.cursor = next;
        self.anchor = next;
        self.marked_range = None;
        self.preferred_x = None;
        if self.find_open {
            self.recompute_find_matches(cx);
        }
        self.ensure_cursor_visible();
        cx.emit(CodeEditorEvent::Change);
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some((prev_text, prev_cursor, prev_anchor)) = self.undo_stack.pop() {
            self.redo_stack
                .push((self.text.clone(), self.cursor, self.anchor));
            self.text = prev_text;
            self.cursor = clamp_char_boundary(&self.text, prev_cursor);
            self.anchor = clamp_char_boundary(&self.text, prev_anchor);
            self.rev = self.rev.wrapping_add(1);
            self.marked_range = None;
            if self.find_open {
                self.recompute_find_matches(cx);
            }
            self.ensure_cursor_visible();
            cx.emit(CodeEditorEvent::Change);
            cx.notify();
        }
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some((next_text, next_cursor, next_anchor)) = self.redo_stack.pop() {
            self.undo_stack
                .push((self.text.clone(), self.cursor, self.anchor));
            self.text = next_text;
            self.cursor = clamp_char_boundary(&self.text, next_cursor);
            self.anchor = clamp_char_boundary(&self.text, next_anchor);
            self.rev = self.rev.wrapping_add(1);
            self.marked_range = None;
            if self.find_open {
                self.recompute_find_matches(cx);
            }
            self.ensure_cursor_visible();
            cx.emit(CodeEditorEvent::Change);
            cx.notify();
        }
    }

    fn toggle_line_comment(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let sel = self.selection_range();
        let start_line_byte = self.text[..sel.start].rfind('\n').map_or(0, |i| i + 1);
        let end_line_byte = self.text[sel.end..]
            .find('\n')
            .map_or(self.text.len(), |i| sel.end + i);
        let block = &self.text[start_line_byte..end_line_byte];
        let lines: Vec<&str> = block.split('\n').collect();
        let all_commented = lines
            .iter()
            .filter(|l| !l.trim().is_empty())
            .all(|l| l.trim_start().starts_with("//"));
        let replaced = lines
            .iter()
            .map(|l| {
                if all_commented {
                    if let Some(idx) = l.find("// ") {
                        format!("{}{}", &l[..idx], &l[idx + 3..])
                    } else if let Some(idx) = l.find("//") {
                        format!("{}{}", &l[..idx], &l[idx + 2..])
                    } else {
                        (*l).to_owned()
                    }
                } else {
                    format!("// {l}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.apply_edit(start_line_byte..end_line_byte, &replaced, cx);
    }

    fn handle_tab(&mut self, shift: bool, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let sel = self.selection_range();
        if !shift && sel.is_empty() {
            self.apply_edit(sel, "  ", cx);
            return;
        }
        let start_line_byte = self.text[..sel.start].rfind('\n').map_or(0, |i| i + 1);
        let end_line_byte = self.text[sel.end..]
            .find('\n')
            .map_or(self.text.len(), |i| sel.end + i);
        let block = &self.text[start_line_byte..end_line_byte];
        let replaced = block
            .split('\n')
            .map(|l| {
                if shift {
                    if let Some(rest) = l.strip_prefix("  ") {
                        rest.to_owned()
                    } else if let Some(rest) = l.strip_prefix('\t') {
                        rest.to_owned()
                    } else if let Some(rest) = l.strip_prefix(' ') {
                        rest.to_owned()
                    } else {
                        l.to_owned()
                    }
                } else {
                    format!("  {l}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.apply_edit(start_line_byte..end_line_byte, &replaced, cx);
    }

    fn handle_enter(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let sel = self.selection_range();
        let line_start = self.text[..sel.start].rfind('\n').map_or(0, |i| i + 1);
        let before = &self.text[line_start..sel.start];
        let indent: String = before
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let extra = if before.trim_end().ends_with('{') || before.trim_end().ends_with('[') {
            "  "
        } else {
            ""
        };
        let insert = format!("\n{indent}{extra}");
        self.apply_edit(sel, &insert, cx);
    }

    fn move_cursor(&mut self, next: usize, extend: bool, clear_pref_x: bool) {
        let pos = clamp_char_boundary(&self.text, next);
        self.cursor = pos;
        if !extend {
            self.anchor = pos;
        }
        if clear_pref_x {
            self.preferred_x = None;
        }
        self.ensure_cursor_visible();
    }

    fn move_vertical(&mut self, delta: isize, extend: bool) {
        let cache = self.layout_cache.borrow();
        let line_starts = &cache.line_starts;
        if line_starts.is_empty() {
            return;
        }
        let cur_line = line_for_offset(line_starts, self.cursor);
        let target_line = (cur_line as isize + delta)
            .clamp(0, (line_starts.len().saturating_sub(1)) as isize)
            as usize;
        let cur_col_bytes = self.cursor.saturating_sub(line_starts[cur_line]);
        let pref_x = self.preferred_x.unwrap_or_else(|| {
            cache
                .shaped_lines
                .get(cur_line)
                .map(|sl| sl.x_for_index(cur_col_bytes))
                .unwrap_or(px(0.))
        });
        let target_col = cache
            .shaped_lines
            .get(target_line)
            .map(|sl| sl.closest_index_for_x(pref_x))
            .unwrap_or(0);
        let target_line_len = self
            .text
            .split('\n')
            .nth(target_line)
            .map(str::len)
            .unwrap_or(0);
        let next_offset = line_starts[target_line] + target_col.min(target_line_len);
        drop(cache);
        self.preferred_x = Some(pref_x);
        self.move_cursor(next_offset, extend, false);
    }

    fn ensure_cursor_visible(&self) {
        if self.read_only {
            return;
        }
        let cache = self.layout_cache.borrow();
        if cache.line_starts.is_empty() || cache.bounds.size.height <= px(0.) {
            return;
        }
        let row = line_for_offset(&cache.line_starts, self.cursor);
        let col_bytes = self.cursor.saturating_sub(cache.line_starts[row]);
        let cursor_y = cache.pad_top + cache.line_height * row as f32;
        let cursor_x = cache
            .shaped_lines
            .get(row)
            .map(|sl| sl.x_for_index(col_bytes))
            .unwrap_or(px(0.));
        let mut offset = self.scroll_handle.offset();
        let view_h = cache.bounds.size.height;
        let view_w =
            (cache.bounds.size.width - cache.gutter_w - cache.pad_left - px(16.)).max(px(40.));
        let margin_y = cache.line_height * 1.5;

        if cursor_y + offset.y < margin_y {
            offset.y = -(cursor_y - margin_y).max(px(0.));
        } else if cursor_y + cache.line_height + offset.y > view_h - margin_y {
            offset.y = -(cursor_y + cache.line_height + margin_y - view_h).max(px(0.));
        }

        if cursor_x + offset.x < px(0.) {
            offset.x = -cursor_x;
        } else if cursor_x + offset.x > view_w {
            offset.x = -(cursor_x - view_w + px(24.));
        }
        self.scroll_handle.set_clamped(offset);
    }

    fn recompute_find_matches(&mut self, cx: &App) {
        self.find_matches.clear();
        self.find_active = None;
        let Some(input) = &self.find_input else {
            return;
        };
        let query = input.read(cx).value().to_string();
        if query.is_empty() {
            return;
        }
        self.find_matches = find_case_insensitive_ranges(&self.text, &query, 1000);
    }

    fn jump_find_match(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.find_matches.is_empty() {
            self.recompute_find_matches(cx);
        }
        if self.find_matches.is_empty() {
            return;
        }
        let len = self.find_matches.len() as isize;
        let next_idx = match self.find_active {
            None => {
                if step >= 0 {
                    0
                } else {
                    self.find_matches.len() - 1
                }
            }
            Some(cur) => ((cur as isize + step).rem_euclid(len)) as usize,
        };
        self.find_active = Some(next_idx);
        let range = self.find_matches[next_idx].clone();
        self.anchor = clamp_char_boundary(&self.text, range.start);
        self.cursor = clamp_char_boundary(&self.text, range.end);
        self.ensure_cursor_visible();
    }

    fn offset_for_point(&self, pt: Point<Pixels>) -> usize {
        let cache = self.layout_cache.borrow();
        if cache.line_starts.is_empty() || cache.line_height <= px(0.) {
            return 0;
        }
        let scroll = self.scroll_handle.offset();
        let local_y = pt.y - cache.bounds.origin.y - cache.pad_top - scroll.y;
        let row = ((f32::from(local_y) / f32::from(cache.line_height)).floor() as isize)
            .clamp(0, (cache.line_starts.len().saturating_sub(1)) as isize)
            as usize;
        let local_x =
            (pt.x - cache.bounds.origin.x - cache.gutter_w - cache.pad_left - scroll.x).max(px(0.));
        let col = cache
            .shaped_lines
            .get(row)
            .map(|sl| sl.closest_index_for_x(local_x))
            .unwrap_or(0);
        let line_len = self.text.split('\n').nth(row).map(str::len).unwrap_or(0);
        clamp_char_boundary(&self.text, cache.line_starts[row] + col.min(line_len))
    }

    fn select_word_at(&mut self, offset: usize) {
        let pos = clamp_char_boundary(&self.text, offset);
        let bytes = self.text.as_bytes();
        let mut s = pos;
        while s > 0 && is_ident_cont(bytes[s - 1]) {
            s -= 1;
        }
        let mut e = pos;
        while e < bytes.len() && is_ident_cont(bytes[e]) {
            e += 1;
        }
        if s == e && e < bytes.len() {
            let step = self.text[e..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(1);
            e += step;
        }
        self.anchor = s;
        self.cursor = e;
    }

    fn select_line_at(&mut self, offset: usize) {
        let pos = clamp_char_boundary(&self.text, offset);
        let s = self.text[..pos].rfind('\n').map_or(0, |i| i + 1);
        let e = self.text[pos..]
            .find('\n')
            .map_or(self.text.len(), |i| pos + i);
        self.anchor = s;
        self.cursor = e;
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        let ks = &event.keystroke;
        let secondary = ks.modifiers.secondary(cx);
        let shift = ks.modifiers.shift;
        let key = ks.key.as_str();

        if secondary {
            match key {
                "a" => {
                    self.anchor = 0;
                    self.cursor = self.text.len();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "c" => {
                    let sel = self.selection_range();
                    let copied = if sel.is_empty() {
                        let s = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
                        let e = self.text[self.cursor..]
                            .find('\n')
                            .map_or(self.text.len(), |i| self.cursor + i);
                        self.text[s..e].to_owned()
                    } else {
                        self.text[sel].to_owned()
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(copied));
                    cx.stop_propagation();
                    return;
                }
                "x" if !self.read_only => {
                    let sel = self.selection_range();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.text[sel.clone()].to_owned(),
                        ));
                        self.apply_edit(sel, "", cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "v" if !self.read_only => {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(pasted) = item.text()
                    {
                        let sel = self.selection_range();
                        self.apply_edit(sel, &pasted, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "z" if !self.read_only => {
                    if shift {
                        self.redo(cx);
                    } else {
                        self.undo(cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "y" if !self.read_only => {
                    self.redo(cx);
                    cx.stop_propagation();
                    return;
                }
                "f" if !self.read_only => {
                    self.open_find(window, cx);
                    cx.stop_propagation();
                    return;
                }
                "/" if !self.read_only => {
                    self.toggle_line_comment(cx);
                    cx.stop_propagation();
                    return;
                }
                "left" => {
                    let next = prev_word_offset(&self.text, self.cursor);
                    self.move_cursor(next, shift, true);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "right" => {
                    let next = next_word_offset(&self.text, self.cursor);
                    self.move_cursor(next, shift, true);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "home" => {
                    self.move_cursor(0, shift, true);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "end" => {
                    self.move_cursor(self.text.len(), shift, true);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "backspace" if !self.read_only => {
                    let sel = self.selection_range();
                    if !sel.is_empty() {
                        self.apply_edit(sel, "", cx);
                    } else {
                        let start = prev_word_offset(&self.text, self.cursor);
                        self.apply_edit(start..self.cursor, "", cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }

        match key {
            "escape" if self.find_open => {
                self.find_open = false;
                self.find_matches.clear();
                self.focus_handle.focus(window, cx);
                cx.stop_propagation();
                cx.notify();
            }
            "left" => {
                let sel = self.selection_range();
                let next = if !shift && !sel.is_empty() {
                    sel.start
                } else {
                    prev_char_offset(&self.text, self.cursor)
                };
                self.move_cursor(next, shift, true);
                cx.stop_propagation();
                cx.notify();
            }
            "right" => {
                let sel = self.selection_range();
                let next = if !shift && !sel.is_empty() {
                    sel.end
                } else {
                    next_char_offset(&self.text, self.cursor)
                };
                self.move_cursor(next, shift, true);
                cx.stop_propagation();
                cx.notify();
            }
            "up" => {
                self.move_vertical(-1, shift);
                cx.stop_propagation();
                cx.notify();
            }
            "down" => {
                self.move_vertical(1, shift);
                cx.stop_propagation();
                cx.notify();
            }
            "pageup" => {
                self.move_vertical(-14, shift);
                cx.stop_propagation();
                cx.notify();
            }
            "pagedown" => {
                self.move_vertical(14, shift);
                cx.stop_propagation();
                cx.notify();
            }
            "home" => {
                let start = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
                self.move_cursor(start, shift, true);
                cx.stop_propagation();
                cx.notify();
            }
            "end" => {
                let end = self.text[self.cursor..]
                    .find('\n')
                    .map_or(self.text.len(), |i| self.cursor + i);
                self.move_cursor(end, shift, true);
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" if !self.read_only => {
                let sel = self.selection_range();
                if !sel.is_empty() {
                    self.apply_edit(sel, "", cx);
                } else if self.cursor > 0 {
                    let prev = prev_char_offset(&self.text, self.cursor);
                    self.apply_edit(prev..self.cursor, "", cx);
                }
                cx.stop_propagation();
            }
            "delete" if !self.read_only => {
                let sel = self.selection_range();
                if !sel.is_empty() {
                    self.apply_edit(sel, "", cx);
                } else if self.cursor < self.text.len() {
                    let next = next_char_offset(&self.text, self.cursor);
                    self.apply_edit(self.cursor..next, "", cx);
                }
                cx.stop_propagation();
            }
            "enter" if !self.read_only => {
                self.handle_enter(cx);
                cx.stop_propagation();
            }
            "tab" if !self.read_only => {
                self.handle_tab(shift, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn on_scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.read_only {
            let Some(delta_x) = ui::horizontal_wheel_delta(event) else {
                return;
            };
            if self.scroll_handle.max_x() > px(0.5) {
                let mut offset = self.scroll_handle.offset();
                offset.x += delta_x;
                self.scroll_handle.set_clamped(offset);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Lines(lines) => point(px(lines.x * 28.), px(lines.y * 28.)),
            ScrollDelta::Pixels(pixels) => pixels,
        };
        let (dx, dy) = if event.modifiers.shift && delta.x == px(0.) {
            (delta.y, px(0.))
        } else {
            (delta.x, delta.y)
        };
        let mut offset = self.scroll_handle.offset();
        let before = offset;
        offset.x += dx;
        offset.y += dy;
        self.scroll_handle.set_clamped(offset);
        let after = self.scroll_handle.offset();
        let scrolled_x = (after.x - before.x).abs() > px(0.1);
        let scrolled_y = (after.y - before.y).abs() > px(0.1);
        if scrolled_x || scrolled_y {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn matching_bracket(&self) -> Option<(usize, usize)> {
        let bytes = self.text.as_bytes();
        if bytes.is_empty() {
            return None;
        }
        let probe = [self.cursor.checked_sub(1), Some(self.cursor)];
        for idx in probe.into_iter().flatten() {
            if idx >= bytes.len() {
                continue;
            }
            let (open, close, forward) = match bytes[idx] {
                b'(' => (b'(', b')', true),
                b'[' => (b'[', b']', true),
                b'{' => (b'{', b'}', true),
                b')' => (b'(', b')', false),
                b']' => (b'[', b']', false),
                b'}' => (b'{', b'}', false),
                _ => continue,
            };
            let mut depth = 0i32;
            if forward {
                for (j, &b) in bytes.iter().enumerate().skip(idx) {
                    if b == open {
                        depth += 1;
                    } else if b == close {
                        depth -= 1;
                        if depth == 0 {
                            return Some((idx, j));
                        }
                    }
                }
            } else {
                for j in (0..=idx).rev() {
                    let b = bytes[j];
                    if b == close {
                        depth += 1;
                    } else if b == open {
                        depth -= 1;
                        if depth == 0 {
                            return Some((j, idx));
                        }
                    }
                }
            }
        }
        None
    }

    fn utf16_to_utf8(&self, range_utf16: Range<usize>) -> Range<usize> {
        let s = utf16_offset_to_utf8(&self.text, range_utf16.start);
        let e = utf16_offset_to_utf8(&self.text, range_utf16.end);
        s.min(e)..s.max(e)
    }

    fn utf8_to_utf16(&self, range: Range<usize>) -> Range<usize> {
        let s = utf8_offset_to_utf16(&self.text, range.start);
        let e = utf8_offset_to_utf16(&self.text, range.end);
        s..e
    }
}

impl EntityInputHandler for CodeEditorState {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.utf16_to_utf8(range_utf16);
        adjusted_range.replace(self.utf8_to_utf16(range.clone()));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let sel = self.selection_range();
        Some(UTF16Selection {
            range: self.utf8_to_utf16(sel),
            reversed: self.cursor < self.anchor,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .clone()
            .map(|range| self.utf8_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = range_utf16
            .map(|r| self.utf16_to_utf8(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selection_range());
        self.apply_edit(range, new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if self.marked_range.is_none() && self.pre_ime_snapshot.is_none() {
            self.pre_ime_snapshot = Some((self.text.clone(), self.cursor, self.anchor));
        }
        let range = range_utf16
            .map(|r| self.utf16_to_utf8(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selection_range());
        let start = clamp_char_boundary(&self.text, range.start);
        let end = clamp_char_boundary(&self.text, range.end).max(start);
        let clean = new_text.replace("\r\n", "\n").replace('\r', "\n");
        self.text.replace_range(start..end, &clean);
        self.rev = self.rev.wrapping_add(1);
        if clean.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(start..(start + clean.len()));
        }
        if let Some(sel_u16) = new_selected_range_utf16 {
            let rel_s = utf16_offset_to_utf8(&clean, sel_u16.start);
            let rel_e = utf16_offset_to_utf8(&clean, sel_u16.end);
            self.anchor = clamp_char_boundary(&self.text, start + rel_s);
            self.cursor = clamp_char_boundary(&self.text, start + rel_e);
        } else {
            self.anchor = clamp_char_boundary(&self.text, start + clean.len());
            self.cursor = self.anchor;
        }
        if self.find_open {
            self.recompute_find_matches(cx);
        }
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.utf16_to_utf8(range_utf16);
        let cache = self.layout_cache.borrow();
        if cache.line_starts.is_empty() {
            return None;
        }
        let scroll = self.scroll_handle.offset();
        let row = line_for_offset(&cache.line_starts, range.start);
        let col_start = range.start.saturating_sub(cache.line_starts[row]);
        let col_end = range.end.saturating_sub(cache.line_starts[row]);
        let sx = cache
            .shaped_lines
            .get(row)
            .map(|sl| sl.x_for_index(col_start))
            .unwrap_or(px(0.));
        let ex = cache
            .shaped_lines
            .get(row)
            .map(|sl| sl.x_for_index(col_end))
            .unwrap_or(sx);
        let top = bounds.origin.y + cache.pad_top + scroll.y + cache.line_height * row as f32;
        let left = bounds.origin.x + cache.gutter_w + cache.pad_left + scroll.x;
        Some(Bounds::from_corners(
            point(left + sx, top),
            point(left + ex.max(sx + px(2.)), top + cache.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let byte_idx = self.offset_for_point(pt);
        Some(utf8_offset_to_utf16(&self.text, byte_idx))
    }
}

impl Render for CodeEditorState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = crate::DARK_MODE.load(Ordering::Relaxed);
        self.ensure_highlights(dark);

        let entity = cx.entity().clone();
        let read_only = self.read_only;
        let find_open = self.find_open && !read_only;
        let line_height_px = (self.font_size_px * 1.56).round();
        let auto_height_px = if read_only {
            let rows = self.line_count().max(1);
            let sb_space = if self.scroll_handle.max_x() > px(0.5) {
                12.
            } else {
                0.
            };
            Some(rows as f32 * line_height_px + 18. + sb_space)
        } else {
            None
        };

        let mut root = div()
            .id(if read_only {
                ("code-view-root", entity.entity_id().as_u64() as usize)
            } else {
                ("code-editor-root", entity.entity_id().as_u64() as usize)
            })
            .track_focus(&self.focus_handle)
            .w_full()
            .min_w_0()
            .when_some(auto_height_px, |d, h| d.h(px(h)).flex_none())
            .when(auto_height_px.is_none(), |d| d.size_full().min_h_0())
            .flex()
            .flex_col()
            .bg(if read_only {
                ui::tokens::inset()
            } else {
                ui::tokens::canvas()
            })
            .on_action(
                cx.listener(|this, _: &crate::layout::SelectLibraryAll, window, cx| {
                    if this.focus_handle.is_focused(window) {
                        this.anchor = 0;
                        this.cursor = this.text.len();
                        cx.stop_propagation();
                        cx.notify();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::layout::CloseSettings, window, cx| {
                    if this.find_open {
                        this.find_open = false;
                        this.find_matches.clear();
                        this.find_active = None;
                        this.focus_handle.focus(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.on_scroll_wheel(event, cx);
            }));

        if find_open && let Some(find_input) = &self.find_input {
            let match_info = if self.find_matches.is_empty() {
                "无匹配".to_owned()
            } else {
                let shown = self.find_active.map_or(1, |idx| idx + 1);
                format!("{}/{}", shown, self.find_matches.len())
            };
            root = root.child(
                div()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .py(px(5.))
                    .bg(ui::tokens::subtle())
                    .border_b_1()
                    .border_color(ui::tokens::border())
                    .flex()
                    .items_center()
                    .gap_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(|event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key.as_str() == "enter" {
                            cx.stop_propagation();
                        }
                    })
                    .child(ui::icon("search", 12., ui::tokens::text_tertiary()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(210.))
                            .relative()
                            .children(ui::layout_probe("workbench-find-input"))
                            .child(ui::compact_input(find_input).w_full()),
                    )
                    .child(
                        ui::overflow_text(
                            ("code-find-count", entity.entity_id().as_u64() as usize),
                            match_info,
                            11.,
                            FontWeight::NORMAL,
                            ui::tokens::text_secondary(),
                            None,
                            true,
                        )
                        .w(px(68.))
                        .flex_none()
                        .text_center(),
                    )
                    .child(
                        ui::icon_button("code-find-prev", "arrow-up", "上一个匹配")
                            .children(ui::layout_probe("workbench-find-prev"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.jump_find_match(-1, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        ui::icon_button("code-find-next", "arrow-down", "下一个匹配").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.jump_find_match(1, cx);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        ui::icon_button("code-find-close", "x", "关闭查找 (Esc)").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.find_open = false;
                                this.find_matches.clear();
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }

        let show_scrollbar = if read_only {
            self.scroll_handle.max_x() > px(0.5)
        } else {
            self.scroll_handle.max_x() > px(0.5) || self.scroll_handle.max_y() > px(0.5)
        };
        let scrollbar = if read_only {
            Scrollbar::horizontal(&self.scroll_handle)
        } else {
            Scrollbar::new(&self.scroll_handle)
        };

        let _ = window;
        root.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.focus_handle.focus(window, cx);
                        let offset = this.offset_for_point(event.position);
                        match event.click_count {
                            2 => {
                                this.select_word_at(offset);
                                this.dragging = false;
                            }
                            3 => {
                                this.select_line_at(offset);
                                this.dragging = false;
                            }
                            _ => {
                                this.move_cursor(offset, event.modifiers.shift, true);
                                this.dragging = true;
                            }
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if this.dragging && event.pressed_button == Some(MouseButton::Left) {
                        let offset = this.offset_for_point(event.position);
                        this.move_cursor(offset, true, true);
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if this.dragging {
                            this.dragging = false;
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if this.dragging {
                            this.dragging = false;
                            cx.notify();
                        }
                    }),
                )
                .child(CodeCanvasElement { entity })
                .when(show_scrollbar, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .child(scrollbar),
                    )
                }),
        )
    }
}

struct CodeCanvasElement {
    entity: Entity<CodeEditorState>,
}

struct CodePrepaint {
    gutter_w: Pixels,
    line_height: Pixels,
    pad_top: Pixels,
    pad_left: Pixels,
    line_starts: Vec<usize>,
    shaped_lines: Vec<ShapedLine>,
    line_numbers: Vec<ShapedLine>,
    placeholder_line: Option<ShapedLine>,
}

impl Element for CodeCanvasElement {
    type RequestLayoutState = ();
    type PrepaintState = CodePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = self.entity.read(cx);
        let dark = crate::DARK_MODE.load(Ordering::Relaxed);
        let font_size = px(state.font_size_px);
        let line_height = px((state.font_size_px * 1.56).round());
        let pad_top = px(8.);
        let pad_left = px(10.);
        let mono_font = Font {
            family: SharedString::from(if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                "Consolas"
            }),
            ..window.text_style().font()
        };
        let base_color: Hsla = ui::tokens::text().into();
        let gutter_color: Hsla = ui::tokens::text_tertiary().into();
        let gutter_active: Hsla = ui::tokens::text().into();

        let lines: Vec<&str> = if state.text.is_empty() {
            vec![""]
        } else {
            state.text.split('\n').collect()
        };
        let total_lines = lines.len().max(1);
        let digits = total_lines.to_string().len().max(2);
        let gutter_w = if state.show_line_numbers {
            px((digits as f32 * 8.2 + 22.).max(40.))
        } else {
            px(0.)
        };

        let mut line_starts = Vec::with_capacity(total_lines);
        let mut offset = 0usize;
        for line in &lines {
            line_starts.push(offset);
            offset += line.len() + 1;
        }

        let active_row = line_for_offset(&line_starts, state.cursor);
        let mut shaped_lines = Vec::with_capacity(total_lines);
        let mut max_line_w = px(0.);
        for (idx, line) in lines.iter().enumerate() {
            let line_start = line_starts[idx];
            let line_end = line_start + line.len();
            let marked_in_line = state.marked_range.as_ref().and_then(|mr| {
                let s = mr.start.max(line_start).min(line_end) - line_start;
                let e = mr.end.max(line_start).min(line_end) - line_start;
                (e > s).then_some(s..e)
            });
            let hl = state
                .cached_highlights
                .get(idx)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let runs = line_text_runs(line, hl, &mono_font, base_color, marked_in_line);
            let shaped = window.text_system().shape_line(
                SharedString::from((*line).to_owned()),
                font_size,
                &runs,
                None,
            );
            if shaped.width > max_line_w {
                max_line_w = shaped.width;
            }
            shaped_lines.push(shaped);
        }

        let mut line_numbers = Vec::new();
        if state.show_line_numbers {
            line_numbers.reserve(total_lines);
            for idx in 0..total_lines {
                let num_text = format!("{:>width$}", idx + 1, width = digits);
                let run = TextRun {
                    len: num_text.len(),
                    font: mono_font.clone(),
                    color: if idx == active_row && !state.read_only {
                        gutter_active
                    } else {
                        gutter_color
                    },
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                line_numbers.push(window.text_system().shape_line(
                    SharedString::from(num_text),
                    font_size,
                    &[run],
                    None,
                ));
            }
        }

        let placeholder_line = if state.text.is_empty() && !state.placeholder.is_empty() {
            let run = TextRun {
                len: state.placeholder.len(),
                font: mono_font,
                color: ui::tokens::text_tertiary().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            Some(window.text_system().shape_line(
                state.placeholder.clone(),
                font_size,
                &[run],
                None,
            ))
        } else {
            None
        };

        let content_w = gutter_w + pad_left + max_line_w + px(36.);
        let extra_bottom = if state.read_only {
            px(12.)
        } else {
            line_height * 4.
        };
        let content_h = pad_top + line_height * total_lines as f32 + extra_bottom;
        let _ = dark;
        state.scroll_handle.update_metrics(
            bounds.size,
            size(
                content_w.max(bounds.size.width),
                content_h.max(bounds.size.height),
            ),
        );
        let next_sb_flags = (
            state.scroll_handle.max_x() > px(0.5),
            state.scroll_handle.max_y() > px(0.5),
        );
        if state.last_scrollbar_flags.get() != next_sb_flags {
            state.last_scrollbar_flags.set(next_sb_flags);
            let entity = self.entity.clone();
            window.on_next_frame(move |_, cx| {
                entity.update(cx, |_, cx| cx.notify());
            });
        }

        {
            let mut cache = state.layout_cache.borrow_mut();
            cache.bounds = bounds;
            cache.gutter_w = gutter_w;
            cache.line_height = line_height;
            cache.pad_top = pad_top;
            cache.pad_left = pad_left;
            cache.line_starts = line_starts.clone();
            cache.shaped_lines = shaped_lines.clone();
        }

        CodePrepaint {
            gutter_w,
            line_height,
            pad_top,
            pad_left,
            line_starts,
            shaped_lines,
            line_numbers,
            placeholder_line,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let state = self.entity.read(cx);
        let focus_handle = state.focus_handle.clone();
        let focused = focus_handle.is_focused(window);
        let read_only = state.read_only;
        let dark = crate::DARK_MODE.load(Ordering::Relaxed);
        let scroll = state.scroll_handle.offset();
        let sel = state.selection_range();
        let cursor = clamp_char_boundary(&state.text, state.cursor);
        let active_row = line_for_offset(&prepaint.line_starts, cursor);
        let matching_brackets = if !read_only && focused {
            state.matching_bracket()
        } else {
            None
        };
        let find_matches = state.find_matches.clone();
        let find_active = state.find_active;
        let text_len = state.text.len();

        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );

        let code_clip = Bounds::new(
            point(bounds.origin.x + prepaint.gutter_w, bounds.origin.y),
            size(
                (bounds.size.width - prepaint.gutter_w).max(px(0.)),
                bounds.size.height,
            ),
        );
        let text_origin_x = bounds.origin.x + prepaint.gutter_w + prepaint.pad_left + scroll.x;
        let text_origin_y = bounds.origin.y + prepaint.pad_top + scroll.y;
        let lh = prepaint.line_height;

        // Visible row bounds for virtualization
        let first_vis = ((f32::from(-(scroll.y + prepaint.pad_top)) / f32::from(lh)).floor()
            as isize)
            .max(0) as usize;
        let vis_count = ((f32::from(bounds.size.height) / f32::from(lh)).ceil() as usize) + 3;
        let last_vis = (first_vis + vis_count).min(prepaint.shaped_lines.len());

        // Paint code area clipped to right of gutter
        window.with_content_mask(Some(ContentMask { bounds: code_clip }), |window| {
            // Active line highlight
            if !read_only && active_row >= first_vis && active_row < last_vis {
                let row_y = text_origin_y + lh * active_row as f32;
                let active_bg = if dark {
                    rgba(0xffffff0a)
                } else {
                    rgba(0x00000007)
                };
                window.paint_quad(fill(
                    Bounds::new(
                        point(code_clip.origin.x, row_y),
                        size(code_clip.size.width, lh),
                    ),
                    active_bg,
                ));
            }

            // Find match highlights
            for (midx, mrange) in find_matches.iter().enumerate() {
                let row = line_for_offset(&prepaint.line_starts, mrange.start);
                if row < first_vis || row >= last_vis {
                    continue;
                }
                let line_start = prepaint.line_starts[row];
                let sl = &prepaint.shaped_lines[row];
                let sx = sl.x_for_index(mrange.start.saturating_sub(line_start));
                let ex = sl.x_for_index(mrange.end.saturating_sub(line_start));
                let color = if find_active == Some(midx) {
                    rgba(0xf59e0b66)
                } else {
                    rgba(0xf59e0b30)
                };
                window.paint_quad(fill(
                    Bounds::new(
                        point(text_origin_x + sx, text_origin_y + lh * row as f32),
                        size((ex - sx).max(px(3.)), lh),
                    ),
                    color,
                ));
            }

            // Matching bracket pair highlights
            if let Some((b1, b2)) = matching_brackets {
                let br_bg = if dark {
                    rgba(0x8ab4ff33)
                } else {
                    rgba(0x3a85f72b)
                };
                for bpos in [b1, b2] {
                    let row = line_for_offset(&prepaint.line_starts, bpos);
                    if row < first_vis || row >= last_vis {
                        continue;
                    }
                    let line_start = prepaint.line_starts[row];
                    let sl = &prepaint.shaped_lines[row];
                    let sx = sl.x_for_index(bpos.saturating_sub(line_start));
                    let ex = sl.x_for_index((bpos + 1).saturating_sub(line_start));
                    window.paint_quad(fill(
                        Bounds::new(
                            point(text_origin_x + sx, text_origin_y + lh * row as f32),
                            size((ex - sx).max(px(6.)), lh),
                        ),
                        br_bg,
                    ));
                }
            }

            // Selection highlight
            if !sel.is_empty() {
                let sel_color = if dark {
                    rgba(0x3a85f755)
                } else {
                    rgba(0x3a85f738)
                };
                for row in first_vis..last_vis {
                    let line_start = prepaint.line_starts[row];
                    let line_end = if row + 1 < prepaint.line_starts.len() {
                        prepaint.line_starts[row + 1] - 1
                    } else {
                        text_len
                    };
                    if sel.end <= line_start || sel.start > line_end {
                        continue;
                    }
                    let s_col = sel
                        .start
                        .saturating_sub(line_start)
                        .min(line_end - line_start);
                    let e_col = sel
                        .end
                        .saturating_sub(line_start)
                        .min(line_end - line_start);
                    let sl = &prepaint.shaped_lines[row];
                    let sx = sl.x_for_index(s_col);
                    let mut ex = sl.x_for_index(e_col);
                    if sel.end > line_end {
                        ex += px(7.);
                    }
                    window.paint_quad(fill(
                        Bounds::new(
                            point(text_origin_x + sx, text_origin_y + lh * row as f32),
                            size((ex - sx).max(px(4.)), lh),
                        ),
                        sel_color,
                    ));
                }
            }

            // Placeholder or shaped syntax-highlighted lines
            if let Some(placeholder) = &prepaint.placeholder_line {
                let _ = placeholder.paint(
                    point(text_origin_x, text_origin_y),
                    lh,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            } else {
                for (row, line) in prepaint
                    .shaped_lines
                    .iter()
                    .enumerate()
                    .take(last_vis)
                    .skip(first_vis)
                {
                    let y = text_origin_y + lh * row as f32;
                    let _ = line.paint(
                        point(text_origin_x, y),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }

            // Caret
            if focused && !read_only && active_row >= first_vis && active_row < last_vis {
                let col_bytes = cursor.saturating_sub(prepaint.line_starts[active_row]);
                let cx_pos = prepaint.shaped_lines[active_row].x_for_index(col_bytes);
                let caret_bounds = Bounds::new(
                    point(
                        text_origin_x + cx_pos,
                        text_origin_y + lh * active_row as f32 + px(2.),
                    ),
                    size(px(1.8), (lh - px(4.)).max(px(10.))),
                );
                window.paint_quad(fill(caret_bounds, ui::tokens::accent()));
            }
        });

        // Paint sticky left line number gutter
        if prepaint.gutter_w > px(0.) {
            let gutter_bounds =
                Bounds::new(bounds.origin, size(prepaint.gutter_w, bounds.size.height));
            window.with_content_mask(
                Some(ContentMask {
                    bounds: gutter_bounds,
                }),
                |window| {
                    window.paint_quad(fill(gutter_bounds, ui::tokens::subtle()));
                    // Right border of gutter
                    window.paint_quad(fill(
                        Bounds::new(
                            point(
                                bounds.origin.x + prepaint.gutter_w - px(1.),
                                bounds.origin.y,
                            ),
                            size(px(1.), bounds.size.height),
                        ),
                        ui::tokens::border_soft(),
                    ));
                    for row in first_vis..last_vis {
                        if let Some(num_line) = prepaint.line_numbers.get(row) {
                            let y = text_origin_y + lh * row as f32;
                            if row == active_row && !read_only {
                                let active_bg = if dark {
                                    rgba(0xffffff0d)
                                } else {
                                    rgba(0x0000000a)
                                };
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(bounds.origin.x, y),
                                        size(prepaint.gutter_w - px(1.), lh),
                                    ),
                                    active_bg,
                                ));
                            }
                            let x = bounds.origin.x + prepaint.gutter_w - num_line.width - px(10.);
                            let _ =
                                num_line.paint(point(x, y), lh, TextAlign::Left, None, window, cx);
                        }
                    }
                },
            );
        }

        if self.entity.read(cx).dragging {
            let entity = self.entity.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                entity.update(cx, |state, cx| {
                    if !state.dragging {
                        return;
                    }
                    if event.pressed_button == Some(MouseButton::Left) {
                        let offset = state.offset_for_point(event.position);
                        state.move_cursor(offset, true, true);
                        cx.notify();
                    } else {
                        state.dragging = false;
                        cx.notify();
                    }
                });
            });
        }
    }
}

fn find_case_insensitive_ranges(text: &str, query: &str, limit: usize) -> Vec<Range<usize>> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut hay = String::with_capacity(text.len());
    let mut hay_to_orig: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (orig_start, ch) in text.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lower in ch.to_lowercase() {
            let n = lower.len_utf8();
            hay.push(lower);
            for _ in 0..n {
                hay_to_orig.push((orig_start, orig_end));
            }
        }
    }
    let mut matches = Vec::new();
    let mut pos = 0;
    while pos < hay.len() {
        let Some(rel) = hay[pos..].find(&needle) else {
            break;
        };
        let hs = pos + rel;
        let he = hs + needle.len();
        if let (Some(&(orig_s, _)), Some(&(_, orig_e))) =
            (hay_to_orig.get(hs), hay_to_orig.get(he.saturating_sub(1)))
            && text.is_char_boundary(orig_s)
            && text.is_char_boundary(orig_e)
            && orig_s < orig_e
        {
            matches.push(orig_s..orig_e);
        }
        pos = he.max(pos + 1);
        while pos < hay.len() && !hay.is_char_boundary(pos) {
            pos += 1;
        }
        if matches.len() >= limit {
            break;
        }
    }
    matches
}

fn clamp_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn prev_char_offset(s: &str, idx: usize) -> usize {
    let idx = clamp_char_boundary(s, idx);
    s[..idx].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next_char_offset(s: &str, idx: usize) -> usize {
    let idx = clamp_char_boundary(s, idx);
    s[idx..]
        .chars()
        .next()
        .map_or(s.len(), |ch| idx + ch.len_utf8())
}

fn prev_word_offset(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
    let bytes = s.as_bytes();
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i > 0 && is_ident_cont(bytes[i - 1]) {
        while i > 0 && is_ident_cont(bytes[i - 1]) {
            i -= 1;
        }
    } else if i > 0 {
        i = prev_char_offset(s, i);
    }
    clamp_char_boundary(s, i)
}

fn next_word_offset(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
    let bytes = s.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < bytes.len() && is_ident_cont(bytes[i]) {
        while i < bytes.len() && is_ident_cont(bytes[i]) {
            i += 1;
        }
    } else if i < bytes.len() {
        i = next_char_offset(s, i);
    }
    clamp_char_boundary(s, i)
}

fn line_for_offset(line_starts: &[usize], offset: usize) -> usize {
    match line_starts.binary_search(&offset) {
        Ok(idx) => idx,
        Err(next) => next.saturating_sub(1),
    }
}

fn utf8_offset_to_utf16(s: &str, byte_offset: usize) -> usize {
    let clamped = clamp_char_boundary(s, byte_offset);
    s[..clamped].encode_utf16().count()
}

fn utf16_offset_to_utf8(s: &str, utf16_offset: usize) -> usize {
    let mut u16_acc = 0usize;
    for (byte_idx, ch) in s.char_indices() {
        if u16_acc >= utf16_offset {
            return byte_idx;
        }
        u16_acc += ch.len_utf16();
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn javascript_lexer_highlights_jsdoc_keywords_strings_numbers_and_brackets() {
        let src = "/**\n * @musicdesk-action\n * @id custom.demo\n */\nasync function run(ctx, item) {\n  const title = \"hello\\nworld\"; // 注释\n  const n = 42;\n  return { ok: true, name: ctx.path.sanitizeSegment(title), n };\n}";
        for dark in [false, true] {
            let per_line = highlight_document("javascript", src, dark);
            assert_eq!(per_line.len(), 9);
            let distinct_colors: HashSet<String> = per_line
                .iter()
                .flatten()
                .filter_map(|(_, st)| st.color.map(|c| format!("{c:?}")))
                .collect();
            assert!(
                distinct_colors.len() >= 6,
                "expected >= 6 distinct VS Code token colors (dark={dark}), got {distinct_colors:?}"
            );
            // Verify JSDoc @musicdesk-action tag is bold
            assert!(
                per_line[1]
                    .iter()
                    .any(|(_, st)| st.font_weight == Some(FontWeight::SEMIBOLD)),
                "expected @musicdesk-action JSDoc tag highlight"
            );
        }
    }

    #[test]
    fn json_lexer_distinguishes_keys_strings_numbers_and_booleans() {
        let src = "{\n  \"name\": \"重命名\",\n  \"count\": 12,\n  \"ok\": true\n}";
        let per_line = highlight_document("json", src, true);
        let distinct_colors: HashSet<String> = per_line
            .iter()
            .flatten()
            .filter_map(|(_, st)| st.color.map(|c| format!("{c:?}")))
            .collect();
        assert!(
            distinct_colors.len() >= 4,
            "expected >= 4 distinct JSON token colors, got {distinct_colors:?}"
        );
    }

    #[test]
    fn line_text_runs_cover_exact_utf8_byte_length_with_cjk() {
        let line = "  const msg = \"C:\\音乐\\demo.flac\"; // 中文注释";
        let spans = &highlight_document("javascript", line, false)[0];
        for (r, _) in spans {
            assert!(
                line.is_char_boundary(r.start) && line.is_char_boundary(r.end),
                "span {r:?} split UTF-8 char boundary in {line:?}"
            );
        }
        let runs = line_text_runs(line, spans, &gpui::font("Consolas"), gpui::black(), None);
        let sum: usize = runs.iter().map(|r| r.len).sum();
        assert_eq!(sum, line.len());
    }

    #[test]
    fn unicode_case_folding_find_maps_original_byte_offsets() {
        // Turkish 'İ' (2 bytes) lowercases to 'i' + combining dot (3 bytes)
        let text = "const city = 'İSTANBUL'; const target = 'MusicDesk';";
        let ranges = find_case_insensitive_ranges(text, "musicdesk", 10);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&text[ranges[0].clone()], "MusicDesk");
    }
}
