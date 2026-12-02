//! Markdown → styled terminal lines.
//!
//! The renderer turns a Markdown source into a list of [`Line`]s, where each
//! line is a list of [`Span`]s carrying display text plus a [`Style`]. Wrapping
//! happens here so both the pager and the plain printer consume identical,
//! already-laid-out output.

use std::{
    io::{self, Write},
    sync::LazyLock,
};

use mermansi::{MermansiOptions, OutputMode, options::MAX_CANVAS_CELLS, render_source};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Parser, Tag, TagEnd};
use syntect::{easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::Theme;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static SYNTAX_THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

use crossterm::{
    queue,
    style::{
        Attribute, Color, Print, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor,
    },
};

/// Inline text attributes attached to a [`Span`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub dim: bool,
    /// Inline code.
    pub code: bool,
    /// Fenced code block text.
    pub code_block: bool,
    pub highlight: bool,
    /// Link text (rendered in the theme's link color + underlined).
    pub link: bool,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
}

impl Style {
    fn with_bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn with_italic(mut self) -> Self {
        self.italic = true;
        self
    }

    fn with_strike(mut self) -> Self {
        self.strike = true;
        self
    }

    fn with_link(mut self) -> Self {
        self.link = true;
        self
    }

    fn merge_from(&mut self, over: &Style) {
        self.bold |= over.bold;
        self.italic |= over.italic;
        self.strike |= over.strike;
        self.underline |= over.underline;
        self.dim |= over.dim;
        self.code |= over.code;
        self.code_block |= over.code_block;
        self.highlight |= over.highlight;
        self.link |= over.link;
        if over.fg.is_some() {
            self.fg = over.fg;
        }
    }
}

/// A run of text sharing one [`Style`].
#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

impl Span {
    pub fn new(text: impl Into<String>, style: Style) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }

    fn width(&self) -> usize {
        self.text.width()
    }
}

/// One rendered terminal row.
pub type Line = Vec<Span>;

pub fn line_width(line: &[Span]) -> usize {
    line.iter().map(Span::width).sum()
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Parse `src` and lay it out into lines at most `width` columns wide.
pub fn render(src: &str, width: usize, theme: &Theme) -> Vec<Line> {
    document(src, width, theme).0
}

pub fn document(src: &str, width: usize, theme: &Theme) -> (Vec<Line>, Vec<Heading>) {
    let mut renderer = Renderer::new(width, *theme);
    for event in Parser::new_ext(src, crate::vault::markdown_options()) {
        renderer.event(event);
    }
    renderer.finish()
}

pub struct Heading {
    pub title: String,
    pub level: usize,
    pub row: usize,
}

/// Write everything without any ANSI styling.
pub fn print_plain(lines: &[Line], out: &mut impl Write) -> io::Result<()> {
    for line in lines {
        for span in line {
            out.write_all(span.text.as_bytes())?;
        }
        out.write_all(b"\n")?;
    }
    out.flush()
}

/// Write everything with ANSI styling, no pager attached.
pub fn print_styled(lines: &[Line], out: &mut impl Write, theme: &Theme) -> io::Result<()> {
    for line in lines {
        write_line_styled(out, line, usize::MAX, theme)?;
        if theme.bg.is_some() {
            queue!(out, ResetColor)?;
        }
        out.write_all(b"\n")?;
    }
    out.flush()
}

/// Write one line, clipping it to `max` display columns.
///
/// Colors resolve per span: explicit `fg` wins, then role flags mapped
/// through the theme, then the theme's default `fg`.
pub fn write_line_styled(
    out: &mut impl Write,
    line: &[Span],
    max: usize,
    theme: &Theme,
) -> io::Result<()> {
    let mut used = 0usize;
    for span in line {
        if used >= max {
            break;
        }
        let text = truncate(&span.text, max - used);
        if text.is_empty() {
            break;
        }
        let fg = span
            .style
            .fg
            .or_else(|| flag_color(&span.style, theme))
            .or(theme.fg);
        if let Some(fg) = fg {
            queue!(out, SetForegroundColor(fg))?;
        }
        if let Some(bg) = span.style.bg.or(theme.bg) {
            queue!(out, SetBackgroundColor(bg))?;
        }
        if span.style.highlight {
            queue!(out, SetAttribute(Attribute::Reverse))?;
        }
        if span.style.bold {
            queue!(out, SetAttribute(Attribute::Bold))?;
        }
        if span.style.dim {
            queue!(out, SetAttribute(Attribute::Dim))?;
        }
        if span.style.italic {
            queue!(out, SetAttribute(Attribute::Italic))?;
        }
        if span.style.underline {
            queue!(out, SetAttribute(Attribute::Underlined))?;
        }
        if span.style.strike {
            queue!(out, SetAttribute(Attribute::CrossedOut))?;
        }
        queue!(
            out,
            Print(&text),
            ResetColor,
            SetAttribute(Attribute::Reset)
        )?;
        // Keep the theme background painted for the rest of the row.
        if let Some(bg) = theme.bg {
            queue!(out, SetBackgroundColor(bg))?;
        }
        used += text.width();
        if text.len() != span.text.len() {
            break;
        }
    }
    Ok(())
}

fn flag_color(style: &Style, theme: &Theme) -> Option<Color> {
    if style.code_block {
        return Some(theme.code_block);
    }
    if style.code {
        return Some(theme.code);
    }
    if style.link {
        return Some(theme.link);
    }
    None
}

/// Clip `text` to at most `max` display columns.
pub(crate) fn truncate(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > max {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

// ---------------------------------------------------------------------------
// Word wrapping
// ---------------------------------------------------------------------------

enum Tok {
    Word { text: String, style: Style },
    Space,
    Break,
}

fn tokenize(spans: &[Span]) -> Vec<Tok> {
    let mut toks = Vec::new();
    for span in spans {
        let mut word = String::new();
        for ch in span.text.chars() {
            if ch == '\n' {
                if !word.is_empty() {
                    toks.push(Tok::Word {
                        text: std::mem::take(&mut word),
                        style: span.style.clone(),
                    });
                }
                toks.push(Tok::Break);
            } else if ch.is_whitespace() {
                if !word.is_empty() {
                    toks.push(Tok::Word {
                        text: std::mem::take(&mut word),
                        style: span.style.clone(),
                    });
                }
                toks.push(Tok::Space);
            } else {
                word.push(ch);
            }
        }
        if !word.is_empty() {
            toks.push(Tok::Word {
                text: word,
                style: span.style.clone(),
            });
        }
    }
    toks
}

/// Greedy word wrap that preserves per-word styling.
fn wrap(spans: &[Span], width: usize) -> Vec<Vec<Span>> {
    if width == 0 {
        return vec![spans.to_vec()];
    }
    let toks = tokenize(spans);
    let mut lines: Vec<Vec<Span>> = Vec::new();
    let mut cur: Vec<Span> = Vec::new();
    let mut cur_w = 0usize;
    let mut pending_space = false;

    for tok in toks {
        match tok {
            Tok::Space => pending_space = !cur.is_empty(),
            Tok::Break => {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0;
                pending_space = false;
            }
            Tok::Word { text, style } => {
                let w = text.width();
                let sep = usize::from(pending_space);
                if cur_w + sep + w > width && !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                    cur_w = 0;
                    pending_space = false;
                }
                if pending_space {
                    let mut space_style = style.clone();
                    space_style.highlight &= cur.last().is_some_and(|span| span.style.highlight);
                    cur.push(Span::new(" ", space_style));
                    cur_w += 1;
                    pending_space = false;
                }
                cur.push(Span::new(text, style));
                cur_w += w;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines
}

// ---------------------------------------------------------------------------
// Renderer
// ---------------------------------------------------------------------------

struct ListCtx {
    ordered: bool,
    next: u64,
    indent: usize,
}

struct TableAcc {
    aligns: Vec<Alignment>,
    head: Option<Vec<Vec<Span>>>,
    rows: Vec<Vec<Vec<Span>>>,
    cur: Vec<Vec<Span>>,
    cell: Vec<Span>,
}

struct Renderer {
    width: usize,
    theme: Theme,
    lines: Vec<Line>,
    headings: Vec<Heading>,
    spans: Vec<Span>,
    style_stack: Vec<Style>,
    link_starts: Vec<usize>,
    link_dests: Vec<String>,
    image_starts: Vec<usize>,
    image_dests: Vec<String>,
    list_stack: Vec<ListCtx>,
    quote_depth: usize,
    in_code: bool,
    code_lang: Option<String>,
    code_source: String,
    in_metadata: bool,
    task_marker: Option<bool>,
    /// First-line/continuation prefixes per open list item (a stack, so
    /// nested lists don't clobber their parent's marker).
    item_prefixes: Vec<(String, String)>,
    table: Option<TableAcc>,
}

fn bullet_for(depth: usize) -> &'static str {
    match depth {
        1 => "•",
        2 => "◦",
        _ => "▪",
    }
}

fn heading_style(level: HeadingLevel, theme: &Theme) -> Style {
    let fg = match level {
        HeadingLevel::H1 => theme.h1,
        HeadingLevel::H2 => theme.h2,
        HeadingLevel::H3 => theme.h3,
        HeadingLevel::H4 => theme.h4,
        HeadingLevel::H5 => theme.h5,
        HeadingLevel::H6 => theme.h6,
    };
    Style {
        bold: true,
        fg: Some(fg),
        ..Style::default()
    }
}

impl Renderer {
    fn new(width: usize, theme: Theme) -> Self {
        Self {
            width,
            theme,
            lines: Vec::new(),
            headings: Vec::new(),
            spans: Vec::new(),
            style_stack: Vec::new(),
            link_starts: Vec::new(),
            link_dests: Vec::new(),
            image_starts: Vec::new(),
            image_dests: Vec::new(),
            list_stack: Vec::new(),
            quote_depth: 0,
            in_code: false,
            code_lang: None,
            code_source: String::new(),
            in_metadata: false,
            task_marker: None,
            item_prefixes: Vec::new(),
            table: None,
        }
    }

    fn finish(mut self) -> (Vec<Line>, Vec<Heading>) {
        let leading = self.lines.iter().take_while(|line| line.is_empty()).count();
        self.lines.drain(..leading);
        while self.lines.last().is_some_and(Line::is_empty) {
            self.lines.pop();
        }
        for heading in &mut self.headings {
            heading.row = heading.row.saturating_sub(leading);
        }
        (self.lines, self.headings)
    }

    fn cur_style(&self) -> Style {
        self.style_stack.last().cloned().unwrap_or_default()
    }

    fn push_line(&mut self, line: Line) {
        // Collapse consecutive blank lines.
        if !line.is_empty() || !matches!(self.lines.last(), Some(prev) if prev.is_empty()) {
            self.lines.push(line);
        }
    }

    fn push_blank(&mut self) {
        self.push_line(Vec::new());
    }

    fn push_text(&mut self, text: &str) {
        if !text.is_empty() {
            let style = self.cur_style();
            self.push_inline_span(Span::new(text, style));
        }
    }

    fn push_marked_text(&mut self, mut text: &str) {
        while let Some((before, marked)) = text.split_once("==") {
            let Some((body, after)) = marked.split_once("==") else {
                break;
            };
            if body.is_empty() || body.trim() != body {
                self.push_text(before);
                self.push_text("==");
                text = marked;
                continue;
            }
            self.push_text(before);
            let style = Style {
                highlight: true,
                ..self.cur_style()
            };
            self.push_inline_span(Span::new(body, style));
            text = after;
        }
        self.push_text(text);
    }

    /// Route inline content: table cells accumulate separately from regular
    /// paragraph spans.
    fn push_inline_span(&mut self, span: Span) {
        match self.table.as_mut() {
            Some(table) => table.cell.push(span),
            None => self.spans.push(span),
        }
    }

    /// Bar prefix for block quotes, repeated per nesting level.
    fn quote_prefix(&self) -> String {
        "▌ ".repeat(self.quote_depth)
    }

    /// Style for borders: table edges, code fences, quote bars.
    fn border_style(&self) -> Style {
        Style {
            fg: Some(self.theme.border),
            ..Style::default()
        }
    }

    /// Style for list markers and line prefixes.
    fn marker_style(&self) -> Style {
        Style {
            fg: Some(self.theme.marker),
            ..Style::default()
        }
    }

    /// Style for block-quote bars.
    fn quote_style(&self) -> Style {
        Style {
            fg: Some(self.theme.quote),
            ..Style::default()
        }
    }

    /// Style for rules and dimmed content (front matter).
    fn rule_style(&self) -> Style {
        Style {
            fg: Some(self.theme.rule),
            ..Style::default()
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if self.in_code {
                    self.code_source.push_str(&text);
                } else if self.in_metadata {
                    self.push_metadata_lines(&text);
                } else {
                    self.push_marked_text(&text);
                }
            }
            Event::Code(code) => {
                let mut style = self.cur_style();
                style.code = true;
                self.push_inline_span(Span::new(code.as_ref(), style));
            }
            Event::FootnoteReference(label) => {
                let mut style = self.cur_style();
                style.dim = true;
                self.push_inline_span(Span::new(format!("[^{label}]"), style));
            }
            Event::SoftBreak => {
                if !self.in_code && !self.in_metadata {
                    self.push_text(" ");
                }
            }
            Event::HardBreak => {
                if !self.in_code && !self.in_metadata {
                    let style = self.cur_style();
                    self.push_inline_span(Span::new("\n", style));
                }
            }
            Event::Rule => {
                if !self.in_metadata {
                    self.push_blank();
                    let bar_w = self
                        .width
                        .saturating_sub(self.quote_prefix().width())
                        .max(3);
                    let mut line = vec![Span::new("─".repeat(bar_w), self.rule_style())];
                    let q = self.quote_prefix();
                    if !q.is_empty() {
                        line.insert(0, Span::new(q, self.border_style()));
                    }
                    self.push_line(line);
                    self.push_blank();
                }
            }
            Event::TaskListMarker(done) => self.task_marker = Some(done),
            Event::InlineMath(math) => {
                let mut style = self.cur_style();
                style.code = true;
                self.push_inline_span(Span::new(format!("${math}$"), style));
            }
            Event::DisplayMath(math) => {
                let mut style = self.cur_style();
                style.code = true;
                self.push_inline_span(Span::new(format!("$${math}$$"), style));
            }
            Event::Html(_) | Event::InlineHtml(_) => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.spans.clear(),
            Tag::Heading { level, .. } => {
                self.push_blank();
                self.spans.clear();
                self.style_stack.push(heading_style(level, &self.theme));
            }
            Tag::BlockQuote(_) => {
                self.quote_depth += 1;
                self.push_blank();
            }
            Tag::CodeBlock(kind) => {
                self.push_blank();
                self.in_code = true;
                self.code_lang = match &kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|ch: char| ch == ',' || ch.is_whitespace())
                        .next()
                        .filter(|lang| !lang.is_empty())
                        .map(str::to_owned),
                    CodeBlockKind::Indented => None,
                };
                if self.is_mermaid() && !self.spans.is_empty() {
                    self.flush_paragraph();
                    self.push_blank();
                }
            }
            Tag::List(start_number) => {
                let indent = if self.list_stack.is_empty() {
                    0
                } else {
                    self.list_stack
                        .last()
                        .map(|ctx| ctx.indent)
                        .unwrap_or_default()
                        + 2
                };
                self.list_stack.push(ListCtx {
                    ordered: start_number.is_some(),
                    next: start_number.unwrap_or(1),
                    indent,
                });
            }
            Tag::Item => {
                // Any pending inline content belongs to the previous item.
                if !self.spans.is_empty() {
                    self.flush_paragraph();
                }
                let depth = self.list_stack.len();
                let (ordered, number, indent) = match self.list_stack.last_mut() {
                    Some(ctx) => {
                        let n = ctx.next;
                        if ctx.ordered {
                            ctx.next += 1;
                        }
                        (ctx.ordered, n, ctx.indent)
                    }
                    None => (false, 1, 0),
                };
                let marker = if ordered {
                    format!("{number}.")
                } else {
                    bullet_for(depth).to_owned()
                };
                let first = format!("{}{marker} ", " ".repeat(indent));
                let cont = " ".repeat(indent + marker.width() + 1);
                self.item_prefixes.push((first, cont));
            }
            Tag::Table(aligns) => {
                self.table = Some(TableAcc {
                    aligns,
                    head: None,
                    rows: Vec::new(),
                    cur: Vec::new(),
                    cell: Vec::new(),
                });
            }
            Tag::TableHead => {
                if let Some(table) = self.table.as_mut() {
                    table.cur.clear();
                }
            }
            Tag::TableRow => {
                if let Some(table) = self.table.as_mut() {
                    table.cur.clear();
                }
            }
            Tag::TableCell => {
                if let Some(table) = self.table.as_mut() {
                    table.cell.clear();
                }
            }
            Tag::Emphasis => self.style_stack.push(self.cur_style().with_italic()),
            Tag::Strong => self.style_stack.push(self.cur_style().with_bold()),
            Tag::Strikethrough => self.style_stack.push(self.cur_style().with_strike()),
            Tag::Link { dest_url, .. } => {
                self.link_starts.push(self.spans.len());
                self.link_dests.push(dest_url.to_string());
                self.style_stack.push(self.cur_style().with_link());
            }
            Tag::Image { dest_url, .. } => {
                self.image_starts.push(self.spans.len());
                self.image_dests.push(dest_url.to_string());
            }
            Tag::MetadataBlock(_) => {
                self.in_metadata = true;
                self.push_blank();
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                if !self.spans.is_empty() {
                    self.flush_paragraph();
                }
                if self.list_stack.is_empty() && self.quote_depth == 0 && !self.in_metadata {
                    self.push_blank();
                }
            }
            TagEnd::Heading(level) => {
                let style = self.style_stack.pop().unwrap_or_default();
                if !self.spans.is_empty() {
                    self.flush_heading(level, &style);
                }
                self.push_blank();
            }
            TagEnd::BlockQuote(_) => {
                self.quote_depth = self.quote_depth.saturating_sub(1);
                self.push_blank();
            }
            TagEnd::CodeBlock => {
                self.in_code = false;
                let source = std::mem::take(&mut self.code_source);
                if self.is_mermaid() {
                    self.flush_mermaid(&source);
                } else {
                    self.flush_code(&source);
                }
                self.push_blank();
            }
            TagEnd::List(_) => {
                self.list_stack.pop();
                self.push_blank();
            }
            TagEnd::Item => {
                if !self.spans.is_empty() {
                    // Tight list items emit text without a Paragraph wrapper.
                    self.flush_paragraph();
                }
                self.item_prefixes.pop();
                self.task_marker = None;
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                self.style_stack.pop();
                if tag == TagEnd::Link {
                    self.decorate_link();
                }
            }
            TagEnd::Image => {
                if let (Some(start), Some(dest)) = (self.image_starts.pop(), self.image_dests.pop())
                {
                    self.decorate_image(start, dest);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.flush_table(table);
                    self.push_blank();
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = self.table.as_mut() {
                    table.head = Some(std::mem::take(&mut table.cur));
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = self.table.as_mut() {
                    table.rows.push(std::mem::take(&mut table.cur));
                }
            }
            TagEnd::TableCell => {
                if let Some(table) = self.table.as_mut() {
                    let cell = std::mem::take(&mut table.cell);
                    table.cur.push(cell);
                }
            }
            TagEnd::MetadataBlock(_) => {
                self.in_metadata = false;
                self.push_blank();
            }
            _ => {}
        }
    }

    // -- inline decorations --------------------------------------------------

    fn decorate_link(&mut self) {
        let Some(start) = self.link_starts.pop() else {
            return;
        };
        let Some(dest) = self.link_dests.pop() else {
            return;
        };
        let start = start.min(self.spans.len());
        let text: String = self.spans[start..]
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        let trimmed = text.trim();
        if !dest.is_empty()
            && trimmed != dest
            && trimmed != dest.trim_end_matches('/')
            && !trimmed.ends_with(&dest)
        {
            self.spans.push(Span::new(
                format!(" ({dest})"),
                Style {
                    dim: true,
                    ..Style::default()
                },
            ));
        }
    }

    fn decorate_image(&mut self, start: usize, dest: String) {
        let start = start.min(self.spans.len());
        let alt_spans: Vec<Span> = self.spans.drain(start..).collect();
        let alt: String = alt_spans.iter().map(|span| span.text.as_str()).collect();

        let mut content = vec![Span::new(
            "🖼 ",
            Style {
                fg: Some(self.theme.image),
                ..Style::default()
            },
        )];
        if alt.trim().is_empty() {
            content.push(Span::new(
                dest,
                Style {
                    link: true,
                    ..Style::default()
                },
            ));
        } else {
            content.extend(alt_spans);
            content.push(Span::new(
                format!(" ({dest})"),
                Style {
                    dim: true,
                    ..Style::default()
                },
            ));
        }
        self.spans.extend(content);
    }

    // -- block flushing ------------------------------------------------------

    fn block_prefixes(&self, extra_cont: usize) -> (String, String) {
        let quote = self.quote_prefix();
        match self.item_prefixes.last() {
            Some((first, cont)) => (format!("{quote}{first}"), format!("{quote}{cont}")),
            None => (quote.clone(), format!("{quote}{}", " ".repeat(extra_cont))),
        }
    }

    fn flush_paragraph(&mut self) {
        let extra_cont = if self.task_marker.is_some() { 4 } else { 0 };
        let (first, cont) = self.block_prefixes(extra_cont);
        let mut spans = std::mem::take(&mut self.spans);
        if let Some(done) = self.task_marker.take() {
            let marker = Span::new(
                if done { "[✓] " } else { "[ ] " },
                Style {
                    bold: true,
                    fg: Some(if done {
                        self.theme.task_done
                    } else {
                        self.theme.task_todo
                    }),
                    ..Style::default()
                },
            );
            let mut with_marker = vec![marker];
            with_marker.append(&mut spans);
            spans = with_marker;
        }
        self.emit_wrapped(&spans, &first, &cont, None);
    }

    fn flush_heading(&mut self, level: HeadingLevel, style: &Style) {
        let quote = self.quote_prefix();
        let spans = std::mem::take(&mut self.spans);
        let title: String = spans.iter().map(|span| span.text.as_str()).collect();
        if !title.trim().is_empty() {
            self.headings.push(Heading {
                title,
                level: level as usize,
                row: self.lines.len(),
            });
        }
        self.emit_wrapped(&spans, &quote, &quote, Some(style));
        if level == HeadingLevel::H1 {
            let bar_w = self.width.saturating_sub(quote.width()).max(3);
            let mut rule = vec![Span::new("─".repeat(bar_w), self.rule_style())];
            if !quote.is_empty() {
                rule.insert(0, Span::new(quote.clone(), self.border_style()));
            }
            self.push_line(rule);
        }
    }

    fn emit_wrapped(&mut self, spans: &[Span], first: &str, cont: &str, over: Option<&Style>) {
        if spans.is_empty() {
            return;
        }
        let body_width = self.width.saturating_sub(first.width().max(cont.width()));
        let wrapped = wrap(spans, body_width);
        for (i, mut seg) in wrapped.into_iter().enumerate() {
            let prefix = if i == 0 { first } else { cont };
            let mut line = Vec::new();
            if !prefix.is_empty() {
                // Quote bars ("▌") and list markers get distinct colors.
                let style = if prefix.starts_with('▌') {
                    self.quote_style()
                } else {
                    self.marker_style()
                };
                line.push(Span::new(prefix, style));
            }
            if let Some(over) = over {
                for span in &mut seg {
                    span.style.merge_from(over);
                }
            }
            line.extend(seg);
            self.push_line(line);
        }
    }

    // -- code blocks ---------------------------------------------------------

    fn is_mermaid(&self) -> bool {
        self.code_lang
            .as_deref()
            .is_some_and(|lang| lang.eq_ignore_ascii_case("mermaid"))
    }

    fn flush_mermaid(&mut self, source: &str) {
        let (_, prefix) = self.block_prefixes(0);
        let width = self.width.saturating_sub(prefix.width());
        let options = MermansiOptions::unicode().with_output_mode(OutputMode::Concise);
        let options = options.with_max_width(width.min(MAX_CANVAS_CELLS / options.max_height));

        if let Ok(diagram) = render_source(source, &options)
            && !diagram.trim().is_empty()
            && diagram.lines().all(|row| row.width() <= width)
        {
            for row in diagram.lines() {
                let mut line = Vec::new();
                if !prefix.is_empty() {
                    line.push(Span::new(&prefix, self.quote_style()));
                }
                let text: String = row.chars().filter(|ch| !ch.is_control()).collect();
                line.push(Span::new(text, Style::default()));
                self.push_line(line);
            }
        } else {
            self.flush_code(source);
        }
    }

    fn open_code_fence(&mut self) {
        let quote = self.quote_prefix();
        let border = self.border_style();
        let mut line = vec![Span::new(format!("{quote}╭─"), border.clone())];
        if let Some(lang) = self.code_lang.clone() {
            line.push(Span::new(
                lang,
                Style {
                    bold: true,
                    ..border.clone()
                },
            ));
            line.push(Span::new(" ", border));
        }
        let used = line_width(&line);
        if self.width > used {
            line.push(Span::new(
                "─".repeat(self.width - used),
                self.border_style(),
            ));
        }
        self.push_line(line);
    }

    fn flush_code(&mut self, source: &str) {
        self.open_code_fence();
        let quote = self.quote_prefix();
        let syntax = self
            .code_lang
            .as_deref()
            .filter(|_| !self.is_mermaid())
            .and_then(|lang| SYNTAXES.find_syntax_by_token(lang));
        let palette = syntax.and_then(|_| SYNTAX_THEMES.themes.get(self.theme.syntax_theme));
        let default_color = palette.and_then(|palette| palette.settings.foreground);
        let mut highlighter = syntax
            .zip(palette)
            .map(|(syntax, palette)| HighlightLines::new(syntax, palette));
        let code_style = Style {
            code_block: true,
            ..Style::default()
        };

        for raw in source.split_inclusive('\n') {
            let mut line = Vec::new();
            if !quote.is_empty() {
                line.push(Span::new(quote.clone(), self.border_style()));
            }
            line.push(Span::new("│ ", self.border_style()));
            let fragments = highlighter
                .as_mut()
                .and_then(|highlighter| highlighter.highlight_line(raw, &SYNTAXES).ok());
            if let Some(fragments) = fragments {
                for (style, text) in fragments {
                    let text = text.trim_end_matches('\n');
                    if !text.is_empty() {
                        let color = style.foreground;
                        let fg = (Some(color) != default_color).then_some(Color::Rgb {
                            r: color.r,
                            g: color.g,
                            b: color.b,
                        });
                        line.push(Span::new(
                            text,
                            Style {
                                fg,
                                ..code_style.clone()
                            },
                        ));
                    }
                }
            } else {
                // A parser error can leave its state inconsistent for subsequent lines.
                highlighter = None;
                line.push(Span::new(raw.trim_end_matches('\n'), code_style.clone()));
            }
            self.push_line(line);
        }
        self.close_code_fence();
    }

    fn close_code_fence(&mut self) {
        let quote = self.quote_prefix();
        let mut line = vec![Span::new(format!("{quote}╰"), self.border_style())];
        line.push(Span::new(
            "─".repeat(self.width.saturating_sub(2 + quote.width())),
            self.border_style(),
        ));
        self.push_line(line);
    }

    // -- metadata blocks (front matter) --------------------------------------

    fn push_metadata_lines(&mut self, text: &str) {
        for raw in text.lines() {
            let line = vec![Span::new(raw, self.rule_style())];
            self.push_line(line);
        }
    }

    // -- tables --------------------------------------------------------------

    fn flush_table(&mut self, table: TableAcc) {
        let ncols = table.aligns.len().max(1);
        let rows: Vec<&Vec<Vec<Span>>> = table.head.iter().chain(table.rows.iter()).collect();

        // Column widths: widest cell, capped at 40 cols, shrunk to fit.
        let mut widths = vec![0usize; ncols];
        for row in &rows {
            for (i, cell) in row.iter().enumerate().take(ncols) {
                let w = line_width(cell).min(40);
                widths[i] = widths[i].max(w);
            }
        }
        let avail = self.width.saturating_sub(2 * ncols + 1).max(4);
        while widths.iter().sum::<usize>() > avail && widths.iter().any(|&w| w > 1) {
            if let Some(widest) = widths.iter_mut().max() {
                *widest -= 1;
            }
        }

        // Header + separator.
        if let Some(head) = &table.head {
            for line in self.table_row_lines(head, &widths, &table.aligns, true) {
                self.push_line(line);
            }
        }
        let sep = format!(
            "├{}┤",
            widths
                .iter()
                .map(|w| "─".repeat(w + 2))
                .collect::<Vec<_>>()
                .join("┼")
        );
        self.push_line(vec![Span::new(sep, self.border_style())]);

        for row in &table.rows {
            for line in self.table_row_lines(row, &widths, &table.aligns, false) {
                self.push_line(line);
            }
        }
    }

    fn table_row_lines(
        &self,
        row: &[Vec<Span>],
        widths: &[usize],
        aligns: &[Alignment],
        header: bool,
    ) -> Vec<Line> {
        let ncols = widths.len();
        let align_of = |i: usize| aligns.get(i).copied().unwrap_or(Alignment::None);

        let mut cells: Vec<Vec<Vec<Span>>> = Vec::with_capacity(ncols);
        for (i, width) in widths.iter().enumerate() {
            let cell = row.get(i).cloned().unwrap_or_default();
            if header {
                let styled: Vec<Span> = cell
                    .into_iter()
                    .map(|mut span| {
                        span.style.merge_from(&Style {
                            bold: true,
                            ..Style::default()
                        });
                        span
                    })
                    .collect();
                cells.push(wrap(&styled, *width));
            } else {
                cells.push(wrap(&cell, *width));
            }
        }
        let nrows = cells.iter().map(Vec::len).max().unwrap_or(1);

        let mut out = Vec::with_capacity(nrows);
        for li in 0..nrows {
            let mut line = vec![Span::new("│", self.border_style())];
            for (i, cell_lines) in cells.iter().enumerate() {
                let text = cell_lines
                    .get(li)
                    .map(|seg| {
                        seg.iter()
                            .map(|span| span.text.as_str())
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let pad = widths[i].saturating_sub(text.width());
                let style = if header {
                    Style {
                        bold: true,
                        ..Style::default()
                    }
                } else {
                    Style::default()
                };
                // One space of padding on each side of every cell.
                let content = match align_of(i) {
                    Alignment::Right => format!("{}{text}", " ".repeat(pad)),
                    Alignment::Center => {
                        let left = pad / 2;
                        format!("{}{text}{}", " ".repeat(left), " ".repeat(pad - left))
                    }
                    _ => format!("{text}{}", " ".repeat(pad)),
                };
                line.push(Span::new(" ", style.clone()));
                line.push(Span::new(content, style.clone()));
                line.push(Span::new(" ", style));
                line.push(Span::new("│", self.border_style()));
            }
            out.push(line);
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEMES;

    fn plain(src: &str, width: usize) -> Vec<String> {
        render(src, width, &THEMES[0])
            .iter()
            .map(|line| {
                line.iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>()
            })
            .collect()
    }

    fn plain_text(src: &str, width: usize) -> String {
        plain(src, width)
            .into_iter()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn renders_mermaid_fences_in_plain_output() {
        let src = "> ~~~Mermaid\n> flowchart TD\n> A[Start] --> B[Finish]\n> ~~~\n";
        let rows = plain(src, 40);
        assert!(rows.iter().any(|row| row.contains("Start")));
        assert!(rows.iter().any(|row| row.contains("Finish")));
        assert!(
            rows.iter()
                .all(|row| row.starts_with("▌ ") && row.width() <= 40)
        );
        assert!(!rows.iter().any(|row| row.contains("flowchart")));
    }

    #[test]
    fn invalid_mermaid_preserves_source_and_following_markdown() {
        let src = "```mermaid\nnot a diagram\n```\n\nAfter";
        let rows = plain(src, 40);
        assert!(rows[0].starts_with("╭─mermaid"));
        assert_eq!(rows[1], "│ not a diagram");
        assert_eq!(rows.last().unwrap(), "After");
    }

    #[test]
    fn inline_markers_highlight_prose_and_leave_code_literal() {
        let lines = render("An ==important note== and `==literal==`.", 80, &THEMES[0]);
        let marked: String = lines
            .iter()
            .flatten()
            .filter(|span| span.style.highlight)
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(marked, "important note");
        assert!(
            plain_text("An ==important note== and `==literal==`.", 80)
                .contains("important note and ==literal==")
        );
    }

    #[test]
    fn fenced_code_highlights_tokens_and_preserves_plain_text() {
        let src = "```rust\nlet count = 42;\n```";
        for theme in THEMES {
            let lines = render(src, 40, theme);
            let code = &lines[1][1..];
            assert!(code.iter().any(|span| span.style.fg.is_some()));
            assert!(
                code.windows(2)
                    .any(|pair| pair[0].style.fg != pair[1].style.fg)
            );
            assert_eq!(
                code.iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>(),
                "let count = 42;"
            );
        }
    }

    #[test]
    fn wraps_paragraphs() {
        let out = plain("one two three four five six", 12);
        assert!(out.iter().all(|line| line.width() <= 12));
        assert_eq!(
            plain_text("one two three four five six", 12),
            "one two three four five six"
        );
        assert!(plain("one two three four five six", 12).len() > 1);
    }

    #[test]
    fn headings_and_rules() {
        let out = plain("# Title\n\ntext", 40);
        assert_eq!(out[0], "Title");
        assert!(out[1].starts_with('─'));
        assert_eq!(out[2], "");
        assert_eq!(out[3], "text");
    }

    #[test]
    fn ordered_and_nested_lists() {
        let out = plain("1. alpha\n2. beta\n   - gamma", 40);
        assert!(out[0].starts_with("1. alpha"));
        assert!(out[1].starts_with("2. beta"));
        assert!(out[2].starts_with("  ◦ gamma"));
    }

    #[test]
    fn code_block_has_borders() {
        let out = plain("```rust\nfn main() {}\n```", 40);
        assert!(out[0].starts_with("╭─"));
        assert!(out[0].contains("rust"));
        assert_eq!(out[1], "│ fn main() {}");
        assert!(out[2].starts_with("╰"));
    }

    #[test]
    fn tables_align_columns() {
        let out = plain("| a | bb |\n|---|----:|\n| 1 | 2 |", 40);
        assert_eq!(out[0], "│ a │ bb │");
        assert!(out[1].starts_with("├"));
        assert_eq!(out[2], "│ 1 │  2 │");
    }

    #[test]
    fn blockquote_prefixes_lines() {
        let out = plain("> quoted line here", 40);
        assert!(out[0].starts_with("▌ quoted"));
    }

    #[test]
    fn task_lists_render_markers() {
        let out = plain("- [x] done\n- [ ] todo", 40);
        assert!(out[0].contains("[✓] done"));
        assert!(out[1].contains("[ ] todo"));
    }

    #[test]
    fn yaml_front_matter_is_dim_but_kept() {
        let out = plain("---\ntitle: hi\n---\n\nbody", 40);
        assert_eq!(out[0], "title: hi");
        assert!(out.iter().any(|line| line == "body"));
    }

    #[test]
    fn ayu_theme_applies_its_colors() {
        let ayu = &THEMES[1];
        let lines = render("# Title\n\n`code`\n```rs\nx\n```\n", 40, ayu);
        // Heading carries the theme's H1 color.
        assert_eq!(lines[0][0].style.fg, Some(ayu.h1));
        // Some line carries fenced-code text flagged for the theme color.
        assert!(lines.iter().any(|l| l.iter().any(|s| s.style.code_block)));
        // The background is painted when the theme defines one.
        assert!(ayu.bg.is_some());
    }
}
