//! Safe mail body rendering: a small, tolerant HTML parser producing [`Block`]s, a plain-text
//! fallback, and a renderer to GPUI elements.
//!
//! Nothing executable survives parsing: `script`, `style`, `iframe`, forms' internals, event
//! attributes and `javascript:` links are dropped. Remote images are kept as references and
//! only loaded when the caller allows it ("Show pictures").

#[path = "native_css.rs"]
mod native_css;

use std::rc::Rc;

use gpui::component::tooltip::Tooltip;
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use crate::theme::{
    RADIUS_MD, SPACE_1, SPACE_2, SPACE_3, TEXT_LG, TEXT_MD, TEXT_SM, TEXT_XL, Theme,
};

// ---------------------------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub code: bool,
    css: native_css::Style,
}

/// A run of text with one style; `link` is a sanitized http(s)/mailto URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub depth: usize,
    /// `Some(n)` for ordered lists.
    pub number: Option<usize>,
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    Heading(u8, Vec<Span>),
    List(Vec<ListItem>),
    Quote(Vec<Block>),
    Panel(Panel, Vec<Block>),
    /// Rows of cells; each cell holds blocks.
    Table(Vec<Vec<Vec<Block>>>),
    Preformatted(String),
    Image {
        src: String,
        alt: String,
        link: Option<String>,
        layout: ImageLayout,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Panel(native_css::Style);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageLayout {
    cover: bool,
    round: bool,
    inset: u8,
    height: Option<u16>,
    width: Option<u16>,
    align: Option<&'static str>,
    background: Option<u32>,
}

/// The sender's own HTML, if any: `None` for an empty body or for plain text the MIME parser
/// wrapped as `<html><body>…<br/>…</body></html>` (plain text keeps the app theme).
pub fn sent_html(html: Option<&str>) -> Option<&str> {
    let html = html.filter(|html| !html.trim().is_empty())?;
    let converted = html
        .strip_prefix("<html><body>")
        .and_then(|inner| inner.strip_suffix("</body></html>"))
        .is_some_and(|inner| !inner.replace("<br/>", "").contains('<'));
    (!converted).then_some(html)
}

/// The `cid:` references of an HTML body (pictures shown inline from MIME parts), in order:
/// `src="cid:…"`, `src=cid:…` and CSS `url(cid:…)`.
pub fn cid_references(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    lower
        .match_indices("cid:")
        .filter(|(start, _)| lower[..*start].trim_end().ends_with(['"', '\'', '=', '(']))
        .map(|(start, _)| {
            let value = &html[start + 4..];
            let end = value
                .find(|c: char| matches!(c, '"' | '\'' | ')' | '>') || c.is_whitespace())
                .unwrap_or(value.len());
            value[..end].to_owned()
        })
        .collect()
}

/// True for an image that would be fetched from the network.
pub fn is_remote(src: &str) -> bool {
    let lower = src.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
}

fn remote_url(src: &str) -> String {
    if src.starts_with("//") {
        format!("https:{src}")
    } else {
        src.to_owned()
    }
}

/// Evict the same resources used by GPUI's image loader, including failed requests.
pub fn reload_pictures(blocks: &[Block], cx: &mut App) {
    for block in blocks {
        match block {
            Block::Image { src, .. } if is_remote(src) => {
                ImageSource::from(remote_url(src)).remove_asset(cx)
            }
            Block::Quote(inner) | Block::Panel(_, inner) => reload_pictures(inner, cx),
            Block::Table(rows) => {
                for cell in rows.iter().flatten() {
                    reload_pictures(cell, cx)
                }
            }
            _ => {}
        }
    }
}

/// Whether any block references a remote image (shows the "Show pictures" bar).
pub fn has_remote_images(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Image { src, .. } => is_remote(src),
        Block::Quote(inner) | Block::Panel(_, inner) => has_remote_images(inner),
        Block::Table(rows) => rows.iter().flatten().any(|cell| has_remote_images(cell)),
        _ => false,
    })
}

// ---------------------------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Close(String),
}

/// Elements whose content is never shown.
const SKIPPED: &[&str] = &[
    "script", "style", "head", "title", "noscript", "template", "iframe", "object", "svg", "math",
    "select", "textarea", "button",
];

fn tokenize(html: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            tokens.push(Token::Text(decode_entities(rest)));
            break;
        };
        if lt > 0 {
            tokens.push(Token::Text(decode_entities(&rest[..lt])));
        }
        rest = &rest[lt..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            continue;
        }
        let closing = rest.starts_with("</");
        let name_start = if closing { 2 } else { 1 };
        let name_len = rest[name_start..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len() - name_start);
        if name_len == 0 {
            // A lone "<" in text.
            tokens.push(Token::Text("<".into()));
            rest = &rest[1..];
            continue;
        }
        let name = rest[name_start..name_start + name_len].to_ascii_lowercase();
        let tag_rest = &rest[name_start + name_len..];
        let Some(end) = tag_end(tag_rest) else {
            break; // Unterminated tag: drop the remainder.
        };
        let inner = &tag_rest[..end];
        rest = &tag_rest[end + 1..];
        if closing {
            tokens.push(Token::Close(name));
            continue;
        }
        if SKIPPED.contains(&name.as_str()) && !inner.trim_end().ends_with('/') {
            let close = format!("</{name}");
            rest = match rest.to_ascii_lowercase().find(&close) {
                Some(index) => {
                    let after = &rest[index..];
                    after.find('>').map_or("", |end| &after[end + 1..])
                }
                None => "",
            };
            continue;
        }
        tokens.push(Token::Open {
            name,
            attrs: parse_attrs(inner),
        });
    }
    tokens
}

/// Index of the `>` closing a tag, ignoring `>` inside quoted attribute values.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (index, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(index),
            _ => {}
        }
    }
    None
}

fn parse_attrs(inner: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut rest = inner.trim_start();
    while !rest.is_empty() {
        let name_len = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '/' || c == '>')
            .unwrap_or(rest.len());
        if name_len == 0 {
            rest = rest[1..].trim_start();
            continue;
        }
        let name = rest[..name_len].to_ascii_lowercase();
        rest = rest[name_len..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (raw, remaining) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let body = &after[1..];
                    let end = body.find(q).unwrap_or(body.len());
                    (&body[..end], body.get(end + 1..).unwrap_or(""))
                }
                _ => {
                    let end = after.find(char::is_whitespace).unwrap_or(after.len());
                    (&after[..end], &after[end..])
                }
            };
            value = decode_entities(raw);
            rest = remaining.trim_start();
        }
        attrs.push((name, value));
    }
    attrs
}

/// Extract one background URL without evaluating CSS or fetching during parsing.
fn background_src(style: &str) -> Option<&str> {
    for decl in native_css::declarations(style) {
        let Some((name, value)) = decl.split_once(':') else {
            continue;
        };
        if !matches!(
            name.trim().to_ascii_lowercase().as_str(),
            "background" | "background-image"
        ) {
            continue;
        }
        let value = value.trim();
        let Some(start) = value.to_ascii_lowercase().find("url(") else {
            continue;
        };
        let rest = value[start + 4..].trim_start();
        let src = match rest.chars().next()? {
            quote @ ('\'' | '"') => rest[1..].split_once(quote)?.0,
            _ => rest.split_once(')')?.0.trim(),
        };
        if is_remote(src) || src.starts_with("cid:") {
            return Some(src);
        }
    }
    None
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Decodes the common named entities and every numeric one.
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest[1..]
            .find(';')
            .filter(|&semi| semi <= 10)
            .and_then(|semi| entity(&rest[1..=semi]).map(|c| (c, semi + 2)));
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| *c != '\0');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bull" => '•',
        "middot" => '·',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "euro" => '€',
        "pound" => '£',
        "deg" => '°',
        "times" => '×',
        "rarr" => '→',
        "larr" => '←',
        "zwnj" | "zwj" | "shy" => '\u{200b}',
        _ => return None,
    })
}

/// Keeps only links that are safe to open.
fn safe_link(href: &str) -> Option<String> {
    let href = href.trim();
    let lower = href.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:"))
        .then(|| href.to_owned())
}

// ---------------------------------------------------------------------------------------------
// Tree building
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    Root,
    Container(Panel),
    Quote,
    Cell,
}

struct Frame {
    kind: FrameKind,
    blocks: Vec<Block>,
    /// Lists opened outside this frame don't receive its text.
    list_base: usize,
}

struct ListState {
    ordered: bool,
    counter: usize,
    item_open: bool,
    items: Vec<ListItem>,
}

struct TableState {
    presentation: bool,
    style: native_css::Style,
    cell_style: native_css::Style,
    rows: Vec<Vec<Vec<Block>>>,
    /// Frame depth of the open cell, if any.
    cell_depth: Option<usize>,
    /// `colspan` of the open cell.
    span: usize,
}

#[derive(Default)]
struct Builder {
    frames: Vec<Frame>,
    divs: Vec<Option<usize>>,
    inline: Vec<Span>,
    heading: Option<u8>,
    css: native_css::Style,
    bold: usize,
    italic: usize,
    underline: usize,
    code: usize,
    pre: usize,
    links: Vec<Option<String>>,
    lists: Vec<ListState>,
    tables: Vec<TableState>,
}

const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "center",
    "address",
    "form",
    "fieldset",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "body",
    "html",
    "caption",
    "thead",
    "tbody",
    "tfoot",
];

impl Builder {
    fn new() -> Self {
        Self {
            frames: vec![Frame {
                kind: FrameKind::Root,
                blocks: Vec::new(),
                list_base: 0,
            }],
            ..Self::default()
        }
    }

    fn style(&self) -> SpanStyle {
        SpanStyle {
            css: if matches!(self.frames.last().map(|f| f.kind), Some(FrameKind::Container(Panel(style))) if style==self.css)
                || self
                    .tables
                    .last()
                    .is_some_and(|table| table.presentation && table.cell_style == self.css)
            {
                native_css::Style {
                    paints_background: false,
                    padding: [0; 4],
                    margin: [0; 4],
                    ..self.css
                }
            } else {
                self.css
            },
            bold: self.bold > 0 || self.heading.is_some(),
            italic: self.italic > 0,
            underline: self.underline > 0,
            code: self.code > 0 || self.pre > 0,
        }
    }

    fn push_raw(&mut self, text: &str) {
        let style = self.style();
        let link = self.links.iter().rev().flatten().next().cloned();
        match self.inline.last_mut() {
            Some(last) if last.style == style && last.link == link => last.text.push_str(text),
            _ => self.inline.push(Span {
                text: text.to_owned(),
                style,
                link,
            }),
        }
    }

    fn text(&mut self, text: &str) {
        if self.pre > 0 {
            self.push_raw(text);
            return;
        }
        let mut collapsed = String::with_capacity(text.len());
        let mut space = self
            .inline
            .last()
            .and_then(|span| span.text.chars().last())
            .is_none_or(char::is_whitespace);
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !space {
                    collapsed.push(' ');
                    space = true;
                }
            } else if c != '\u{200b}' {
                collapsed.push(c);
                space = false;
            }
        }
        if !collapsed.is_empty() {
            self.push_raw(&collapsed);
        }
    }

    fn line_break(&mut self) {
        self.push_raw("\n");
    }

    /// Takes the pending inline content, trimmed; `None` when blank.
    fn take_inline(&mut self) -> Option<Vec<Span>> {
        let mut spans = std::mem::take(&mut self.inline);
        while let Some(last) = spans.last_mut() {
            let trimmed = last.text.trim_end().len();
            last.text.truncate(trimmed);
            if last.text.is_empty() {
                spans.pop();
            } else {
                break;
            }
        }
        while let Some(first) = spans.first_mut() {
            let trimmed = first.text.trim_start().to_owned();
            first.text = trimmed;
            if first.text.is_empty() {
                spans.remove(0);
            } else {
                break;
            }
        }
        (!spans.is_empty()).then_some(spans)
    }

    fn frame(&mut self) -> &mut Frame {
        // The root frame is never popped.
        let last = self.frames.len() - 1;
        &mut self.frames[last]
    }

    /// The open list item that receives text, if it belongs to the current frame.
    fn open_item(&mut self) -> Option<&mut ListItem> {
        let base = self.frames.last().map_or(0, |frame| frame.list_base);
        if self.lists.len() <= base {
            return None;
        }
        let list = self.lists.last_mut()?;
        if list.item_open {
            list.items.last_mut()
        } else {
            None
        }
    }

    fn flush(&mut self) {
        if self.pre > 0 {
            let text: String = self.inline.drain(..).map(|span| span.text).collect();
            let text = text.trim_matches('\n').to_owned();
            if !text.trim().is_empty() {
                self.push_block(Block::Preformatted(text));
            }
            return;
        }
        let Some(spans) = self.take_inline() else {
            return;
        };
        if let Some(item) = self.open_item() {
            if !item.spans.is_empty() {
                item.spans.push(Span {
                    text: "\n".into(),
                    style: SpanStyle::default(),
                    link: None,
                });
            }
            item.spans.extend(spans);
            return;
        }
        let block = match self.heading {
            Some(level) => Block::Heading(level, spans),
            None => Block::Paragraph(spans),
        };
        self.frame().blocks.push(block);
    }

    fn push_block(&mut self, block: Block) {
        if let Some(item) = self.open_item() {
            if let Block::Image { alt, .. } = &block
                && !alt.trim().is_empty()
            {
                item.spans.push(Span {
                    text: format!(" [{}]", alt.trim()),
                    style: SpanStyle::default(),
                    link: None,
                });
            }
            if matches!(block, Block::Image { .. }) {
                return;
            }
        }
        self.frame().blocks.push(block);
    }

    fn push_frame(&mut self, kind: FrameKind) {
        let list_base = self.lists.len();
        self.frames.push(Frame {
            kind,
            blocks: Vec::new(),
            list_base,
        });
    }

    /// Pops the top frame (never the root) and returns its blocks.
    fn pop_frame(&mut self) -> Vec<Block> {
        if self.frames.len() <= 1 {
            return Vec::new();
        }
        self.frames
            .pop()
            .map(|frame| frame.blocks)
            .unwrap_or_default()
    }

    fn finish_container(&mut self) {
        let kind = self.frame().kind;
        let blocks = self.pop_frame();
        if !blocks.is_empty() {
            self.push_block(match kind {
                FrameKind::Container(panel) => Block::Panel(panel, blocks),
                _ => Block::Quote(blocks),
            });
        }
    }

    fn close_quote(&mut self) {
        if self
            .frames
            .last()
            .is_some_and(|frame| frame.kind == FrameKind::Quote)
        {
            self.flush();
            self.finish_container();
        }
    }

    fn close_list(&mut self) {
        self.flush();
        let Some(list) = self.lists.pop() else {
            return;
        };
        let base = self.frames.last().map_or(0, |frame| frame.list_base);
        if self.lists.len() > base {
            if let Some(parent) = self.lists.last_mut() {
                parent.items.extend(list.items);
            }
        } else if !list.items.is_empty() {
            self.push_block(Block::List(list.items));
        }
    }

    fn open_item_tag(&mut self) {
        self.flush();
        let base = self.frames.last().map_or(0, |frame| frame.list_base);
        if self.lists.len() <= base {
            self.lists.push(ListState {
                ordered: false,
                counter: 0,
                item_open: false,
                items: Vec::new(),
            });
        }
        let depth = self.lists.len() - 1 - base;
        if let Some(list) = self.lists.last_mut() {
            list.counter += 1;
            list.item_open = true;
            list.items.push(ListItem {
                depth,
                number: list.ordered.then_some(list.counter),
                spans: Vec::new(),
            });
        }
    }

    fn close_cell(&mut self) {
        let Some(depth) = self.tables.last().and_then(|table| table.cell_depth) else {
            return;
        };
        self.flush();
        while self.frames.len() > depth + 1 {
            self.finish_container();
        }
        let blocks = self.pop_frame();
        if let Some(table) = self.tables.last_mut() {
            table.cell_depth = None;
            let blocks = if table.presentation
                && (!blocks.is_empty()
                    || table.cell_style.width.is_some()
                    || table.cell_style.height.is_some())
            {
                vec![Block::Panel(Panel(table.cell_style), blocks)]
            } else {
                blocks
            };
            // A spanning cell is followed by blank cells so later columns stay aligned.
            let filler = if blocks.is_empty() || table.presentation {
                0
            } else {
                table.span - 1
            };
            let cells = std::iter::once(blocks)
                .chain((0..filler).map(|_| vec![Block::Paragraph(Vec::new())]));
            match table.rows.last_mut() {
                Some(row) => row.extend(cells),
                None => table.rows.push(cells.collect()),
            }
        }
    }

    fn open_cell(&mut self, span: usize) {
        if self.tables.is_empty() {
            return;
        }
        self.close_cell();
        self.flush();
        self.push_frame(FrameKind::Cell);
        let depth = self.frames.len() - 1;
        if let Some(table) = self.tables.last_mut() {
            table.cell_depth = Some(depth);
            table.cell_style = self.css;
            table.span = span;
        }
    }

    fn close_table(&mut self) {
        self.close_cell();
        self.flush();
        let Some(mut table) = self.tables.pop() else {
            return;
        };
        let rows: Vec<Vec<Vec<Block>>> = table
            .rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .filter(|cell| !cell.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|row| !row.is_empty())
            .collect();
        // A fixed-width photo grid may be wider than its table's declared
        // width. HTML table widths are minimums when cells have intrinsic sizes.
        if table.presentation {
            for row in &rows {
                let mut pixels = 0u16;
                for cell in row {
                    if let [Block::Panel(_, children)] = cell.as_slice()
                        && let Some(Block::Image { layout, .. }) = children.first()
                        && layout.cover
                    {
                        pixels = pixels
                            .saturating_add(layout.width.unwrap_or(0))
                            .saturating_add(2 * u16::from(layout.inset));
                    }
                }
                if (320..=1600).contains(&pixels) && table.style.width.is_some_and(|w| w < pixels) {
                    table.style.width = Some(pixels);
                    table.style.max_width = Some(pixels);
                }
            }
        }
        let mut content = if rows.iter().all(|row| row.len() <= 1) {
            rows.into_iter().flatten().flatten().collect::<Vec<_>>()
        } else {
            vec![Block::Table(rows)]
        };
        // Preserve the overlaid marker when a portrait spans two rows.
        if let [Block::Panel(first, portrait), Block::Panel(_, second)] = content.as_mut_slice()
            && first.0.spans_rows
            && let [Block::Panel(marker, empty)] = second.as_slice()
            && empty.is_empty()
            && marker.0.float_right
            && marker.0.radius == u8::MAX
        {
            portrait.append(second);
            content.pop();
        }
        if table.presentation && !content.is_empty() {
            if let Some(width) = table.style.width
                && width >= 320
                && let Some(inner) = body_width(&content)
                && inner > width
            {
                table.style.width = Some(inner);
                table.style.max_width = Some(inner);
            }
            // The outer cell places a compact table. Its own cell alignment
            // only controls the text within the button.
            if let Some(align) = table.style.table_align
                && let [Block::Panel(cell, children)] = content.as_mut_slice()
                && matches!(children.as_slice(),[Block::Paragraph(spans)] if spans.first().is_some_and(|s|s.style.css.inline_block))
            {
                cell.0.align = Some(align);
            }
            self.push_block(Block::Panel(Panel(table.style), content));
        } else {
            for block in content {
                self.push_block(block);
            }
        }
    }

    fn open(&mut self, name: &str, attrs: &[(String, String)]) {
        if name == "div" {
            // Keep the box around all of its children, including nested tables.
            // Plain wrappers remain transparent to lists and paragraph layout.
            let style = self.css;
            let wrap = self.frames.len() < 32
                && !style.inline_block
                && !(style.width.is_some() && style.height.is_some())
                && (style.padding != [0; 4]
                    || style.margin != [0; 4]
                    || style.border.is_some()
                    || style.width.is_some()
                    || style.radius > 0);
            if wrap {
                self.flush();
                self.push_frame(FrameKind::Container(Panel(style)));
            }
            self.divs.push(wrap.then_some(self.frames.len()));
        }
        match name {
            "span" if self.css.block => self.flush(),
            "br" => self.line_break(),
            "hr" => {
                self.flush();
                self.push_block(Block::Rule);
            }
            "div"
                if self.css.width.is_some_and(|w| w > 1)
                    && self.css.height.is_some_and(|h| h > 1) =>
            {
                self.flush();
                let style = attr(attrs, "style").unwrap_or_default();
                if let Some(src) = background_src(style) {
                    self.push_block(Block::Image {
                        src: src.to_owned(),
                        alt: String::new(),
                        link: self.links.iter().rev().flatten().next().cloned(),
                        layout: ImageLayout {
                            cover: true,
                            round: self.css.radius == u8::MAX,
                            inset: self.css.margin[0],
                            width: self.css.width.map(|w| {
                                w.saturating_add(
                                    u16::from(self.css.padding[1]) + u16::from(self.css.padding[3]),
                                )
                            }),
                            height: self.css.height.map(|h| {
                                h.saturating_add(
                                    u16::from(self.css.padding[0]) + u16::from(self.css.padding[2]),
                                )
                            }),
                            align: self.css.align,
                            background: self.css.background,
                        },
                    });
                } else if self.css.radius == u8::MAX
                    && self.css.paints_background
                    && self.css.float_right
                {
                    self.push_block(Block::Panel(Panel(self.css), Vec::new()));
                }
            }
            "img" => {
                let tiny = ["width", "height"]
                    .iter()
                    .any(|key| matches!(attr(attrs, key).map(str::trim), Some("0" | "1" | "1px")));
                let src = attr(attrs, "src").unwrap_or_default().trim().to_owned();
                if !tiny && !src.is_empty() {
                    self.flush();
                    let alt = attr(attrs, "alt").unwrap_or_default().trim().to_owned();
                    self.push_block(Block::Image {
                        src,
                        alt,
                        link: self.links.last().cloned().flatten(),
                        layout: ImageLayout {
                            height: self.css.height,
                            round: self.css.radius == u8::MAX,
                            width: self.css.width,
                            align: self.css.align,
                            background: self.css.background,
                            ..Default::default()
                        },
                    });
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = name[1..].parse().ok();
            }
            "pre" => {
                self.flush();
                self.pre += 1;
            }
            "blockquote" => {
                self.flush();
                self.push_frame(FrameKind::Quote);
            }
            "ul" | "ol" | "menu" => {
                self.flush();
                let start = attr(attrs, "start")
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(1);
                self.lists.push(ListState {
                    ordered: name == "ol",
                    counter: start.saturating_sub(1),
                    item_open: false,
                    items: Vec::new(),
                });
            }
            "li" => self.open_item_tag(),
            "table" => {
                self.flush();
                self.tables.push(TableState {
                    presentation: (attr(attrs, "role") == Some("presentation")
                        || (attr(attrs, "role").is_none()
                            && attr(attrs, "border").is_none_or(|v| v == "0")
                            && ["cellspacing", "cellpadding"]
                                .iter()
                                .all(|key| attr(attrs, key) == Some("0"))))
                        && self.tables.len() < 24,
                    style: self.css,
                    cell_style: Default::default(),
                    rows: Vec::new(),
                    cell_depth: None,
                    span: 1,
                });
            }
            "tr" => {
                self.close_cell();
                if let Some(table) = self.tables.last_mut() {
                    table.rows.push(Vec::new());
                }
            }
            "td" | "th" => {
                let span = attr(attrs, "colspan")
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 20);
                self.open_cell(span);
                if name == "th" {
                    self.bold += 1;
                }
            }
            "b" | "strong" => self.bold += 1,
            "i" | "em" | "cite" => self.italic += 1,
            "u" | "ins" => self.underline += 1,
            "code" | "tt" | "kbd" | "samp" => self.code += 1,
            "a" => self.links.push(attr(attrs, "href").and_then(safe_link)),
            _ if BLOCK_TAGS.contains(&name) => self.flush(),
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "span" if self.css.block => self.flush(),
            "div" => {
                self.flush();
                if self.divs.pop().flatten() == Some(self.frames.len())
                    && matches!(self.frame().kind, FrameKind::Container(_))
                {
                    self.finish_container();
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = None;
            }
            "pre" => {
                self.flush();
                self.pre = self.pre.saturating_sub(1);
            }
            "blockquote" => self.close_quote(),
            "ul" | "ol" | "menu" => self.close_list(),
            "li" => {
                self.flush();
                if let Some(list) = self.lists.last_mut() {
                    list.item_open = false;
                }
            }
            "table" => self.close_table(),
            "tr" => self.close_cell(),
            "td" => self.close_cell(),
            "th" => {
                self.close_cell();
                self.bold = self.bold.saturating_sub(1);
            }
            "b" | "strong" => self.bold = self.bold.saturating_sub(1),
            "i" | "em" | "cite" => self.italic = self.italic.saturating_sub(1),
            "u" | "ins" => self.underline = self.underline.saturating_sub(1),
            "code" | "tt" | "kbd" | "samp" => self.code = self.code.saturating_sub(1),
            "a" => {
                self.links.pop();
            }
            _ if BLOCK_TAGS.contains(&name) => self.flush(),
            _ => {}
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        while !self.tables.is_empty() {
            self.close_table();
        }
        while !self.lists.is_empty() {
            self.close_list();
        }
        while self.frames.len() > 1 {
            self.flush();
            self.finish_container();
        }
        self.flush();
        self.frames
            .pop()
            .map(|frame| frame.blocks)
            .unwrap_or_default()
    }
}

/// Elements without content or closing tag.
const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "wbr",
];

/// Hidden content: newsletter preheaders (`display:none`), `hidden`, Outlook's `mso-hide:all`.
fn is_hidden(attrs: &[(String, String)]) -> bool {
    if attr(attrs, "hidden").is_some() {
        return true;
    }
    let style: String = attr(attrs, "style")
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if style.contains("color:transparent") && style.contains("font-size:1px") {
        return true;
    }
    style.split(';').any(|rule| {
        rule.starts_with("display:none")
            || rule.starts_with("mso-hide:all")
            || rule.starts_with("visibility:hidden")
    })
}

/// Parses an HTML mail body into display blocks.
pub fn parse(html: &str) -> Vec<Block> {
    parse_at_width(html, 1024)
}

pub fn parse_at_width(html: &str, width: u16) -> Vec<Block> {
    let mut builder = Builder::new();
    // Hidden element being skipped: its name and how many of the same are open inside it.
    let mut hidden: Option<(String, usize)> = None;
    let tokens = tokenize(html);
    let css = native_css::screen_rules(&native_css::embedded(html), width);
    let mut cascade = native_css::Cascade::new(&css);
    for token in &tokens {
        if let Some((name, depth)) = hidden.as_mut() {
            match token {
                Token::Open { name: open, .. } if open == &*name => *depth += 1,
                Token::Close(close) if close == &*name => {
                    *depth -= 1;
                    if *depth == 0 {
                        hidden = None;
                    }
                }
                _ => {}
            }
            continue;
        }
        match token {
            Token::Text(text) => builder.text(text),
            Token::Open { name, attrs } => {
                let style = cascade.open(name, attrs);
                let void = VOID_TAGS.contains(&name.as_str());
                if style.hidden || is_hidden(attrs) {
                    if !void {
                        hidden = Some((name.clone(), 1));
                    }
                    cascade.close(name);
                } else {
                    builder.css = style;
                    builder.open(name, attrs);
                    if void {
                        cascade.close(name);
                        builder.css = cascade.current();
                    }
                }
            }
            Token::Close(name) => {
                builder.close(name);
                cascade.close(name);
                builder.css = cascade.current();
            }
        }
    }
    builder.finish()
}

/// Splits plain text on http(s) URLs: `(text, is_url)` runs, in order.
fn url_runs(line: &str) -> Vec<(&str, bool)> {
    let mut runs = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let next = ["https://", "http://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme))
            .min();
        let Some(start) = next else {
            runs.push((rest, false));
            break;
        };
        if start > 0 {
            runs.push((&rest[..start], false));
        }
        let url_part = &rest[start..];
        let end = url_part
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(url_part.len());
        let url = url_part[..end].trim_end_matches(['.', ',', ')', ';', ':', '!', '?']);
        // A scheme alone ("http://") is text.
        runs.push((url, !url.ends_with("://")));
        rest = &rest[start + url.len().max(1)..];
    }
    runs
}

/// Splits plain text on URLs, making them links.
fn linkify(line: &str, spans: &mut Vec<Span>) {
    for (text, is_url) in url_runs(line) {
        push_plain(spans, text, is_url.then(|| text.to_owned()));
    }
}

/// CSS colors of a page shown in the app theme.
pub struct PageColors {
    pub background: String,
    pub text: String,
    pub muted: String,
    pub link: String,
    pub border: String,
    /// Dark theme: form controls and scrollbars follow it.
    pub dark: bool,
}

impl PageColors {
    fn scheme(&self) -> &'static str {
        if self.dark { "dark" } else { "light" }
    }
}

/// Whether the sender's HTML sets colors or backgrounds of its own (`color:`, `bgcolor=`,
/// `background…`): such a page is shown as designed, on white. Text inside the mail that only
/// mentions these words may also match: the page then just keeps its white paper.
pub fn has_own_colors(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let sets = |word: &str, next: &[char]| {
        lower
            .match_indices(word)
            .any(|(at, _)| lower[at + word.len()..].trim_start().starts_with(next))
    };
    sets("color", &[':', '=']) || sets("background", &[':', '=', '-'])
}

/// A photo pasted in a message is often wider than the pane: shrink it instead of making the
/// whole message scroll sideways. Zero specificity (the sender's CSS wins); pictures with a set
/// height (they would be squashed) or in a table (newsletter layouts) keep their size.
const FIT_PICTURES: &str =
    ":where(img:not([height],[style*=\"height\"],table img)){max-width:100%;}";

/// The sender's HTML (with no colors of its own, see `has_own_colors`) in the app's colors:
/// it reads like the rest of the pane, in light and dark themes.
pub fn with_app_colors(html: &str, colors: &PageColors) -> String {
    let style = format!(
        "<style>:root{{color-scheme:{};}}html,body{{background:{};color:{};}}a{{color:{};}}:where(html){{font-family:{};}}{FIT_PICTURES}</style>",
        colors.scheme(),
        colors.background,
        colors.text,
        colors.link,
        crate::theme::CSS_UI_FONT,
    );
    insert_style(html, &style)
}

/// Only supply the browser default. Inherited styles and author rules win.
pub fn with_default_font(html: &str) -> String {
    insert_style(
        html,
        &format!(
            "<style>:where(html){{font-family:{};}}{FIT_PICTURES}</style>",
            crate::theme::CSS_UI_FONT
        ),
    )
}

/// Designed HTML (with colors of its own) on white paper, in the dark theme. The white is the
/// page's own body background, not the web view's: that one stays the pane color, so nothing
/// ever flashes white while a page loads or the view is moved. Zero specificity and no
/// `bgcolor`/`background` attribute: any background the sender gives the body wins.
pub fn on_white(html: &str) -> String {
    insert_style(
        html,
        &format!(
            "<style>:where(body:not([bgcolor],[background])){{background-color:#fff;}}:where(html){{font-family:{};}}{FIT_PICTURES}</style>",
            crate::theme::CSS_UI_FONT
        ),
    )
}

/// `style` inserted after the doctype: anything before it would switch the page to quirks mode.
fn insert_style(html: &str, style: &str) -> String {
    let trimmed = html.trim_start();
    let at = trimmed
        .get(..9)
        .filter(|start| start.eq_ignore_ascii_case("<!doctype"))
        .and_then(|_| trimmed.find('>'))
        .map_or(0, |end| html.len() - trimmed.len() + end + 1);
    format!("{}{style}{}", &html[..at], &html[at..])
}

/// A plain-text body as an HTML page in the app's colors, for the web view (selectable text):
/// escaped, wrapped as written, URLs as links, `>` lines as quotes.
pub fn plain_page(text: &str, colors: &PageColors) -> String {
    let mut body = String::new();
    let mut in_quote = false;
    for line in text.lines() {
        let quoted = line.trim_start().strip_prefix('>');
        if quoted.is_some() != in_quote {
            body.push_str(if in_quote {
                "</blockquote>"
            } else {
                "<blockquote>"
            });
            in_quote = quoted.is_some();
        }
        let line = quoted.map_or(line, |rest| rest.strip_prefix(' ').unwrap_or(rest));
        for (run, is_url) in url_runs(line) {
            let run_html = escape_html(run);
            if is_url {
                body.push_str(&format!("<a href=\"{run_html}\">{run_html}</a>"));
            } else {
                body.push_str(&run_html);
            }
        }
        body.push('\n');
    }
    if in_quote {
        body.push_str("</blockquote>");
    }
    let PageColors {
        background,
        text,
        muted,
        link,
        border,
        ..
    } = colors;
    let scheme = colors.scheme();
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>\
         :root{{color-scheme:{scheme};}}\
         html,body{{margin:0;background:{background};color:{text};}}\
         body{{padding:0 16px 16px;font:14px/1.55 'Segoe UI',system-ui,-apple-system,sans-serif;\
         white-space:pre-wrap;overflow-wrap:anywhere;}}\
         a{{color:{link};}}\
         blockquote{{margin:4px 0;padding-left:10px;border-left:3px solid {border};color:{muted};}}\
         ::selection{{background:{link};color:#fff;}}\
         </style></head><body>{body}</body></html>"
    )
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn push_plain(spans: &mut Vec<Span>, text: &str, link: Option<String>) {
    if text.is_empty() {
        return;
    }
    match spans.last_mut() {
        Some(last) if last.link.is_none() && link.is_none() => last.text.push_str(text),
        _ => spans.push(Span {
            text: text.to_owned(),
            style: SpanStyle::default(),
            link,
        }),
    }
}

/// Plain-text body: paragraphs on blank lines, `>` lines become quotes, URLs become links.
pub fn parse_plain(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if line.trim_start().starts_with('>') {
            let mut quoted = Vec::new();
            while index < lines.len() && lines[index].trim_start().starts_with('>') {
                let inner = lines[index].trim_start()[1..].strip_prefix(' ');
                quoted.push(inner.unwrap_or(&lines[index].trim_start()[1..]));
                index += 1;
            }
            blocks.push(Block::Quote(parse_plain(&quoted.join("\n"))));
            continue;
        }
        let mut spans = Vec::new();
        while index < lines.len()
            && !lines[index].trim().is_empty()
            && !lines[index].trim_start().starts_with('>')
        {
            if !spans.is_empty() {
                push_plain(&mut spans, "\n", None);
            }
            linkify(lines[index].trim_end(), &mut spans);
            index += 1;
        }
        blocks.push(Block::Paragraph(spans));
    }
    blocks
}

/// Visible text of blocks (copy to clipboard, quoting in replies).
pub fn to_text(blocks: &[Block]) -> String {
    fn spans_text(spans: &[Span]) -> String {
        spans.iter().map(|span| span.text.as_str()).collect()
    }
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            Block::Paragraph(spans) | Block::Heading(_, spans) => parts.push(spans_text(spans)),
            Block::List(items) => parts.push(
                items
                    .iter()
                    .map(|item| {
                        let marker = item.number.map_or("•".to_owned(), |n| format!("{n}."));
                        format!(
                            "{}{marker} {}",
                            "  ".repeat(item.depth),
                            spans_text(&item.spans)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Block::Panel(_, inner) => parts.push(to_text(inner)),
            Block::Quote(inner) => parts.push(
                to_text(inner)
                    .lines()
                    .map(|line| format!("> {line}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Block::Table(rows) => parts.push(
                rows.iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| to_text(cell))
                            .collect::<Vec<_>>()
                            .join("\t")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Block::Preformatted(text) => parts.push(text.clone()),
            Block::Image { alt, .. } if !alt.is_empty() => parts.push(format!("[{alt}]")),
            Block::Image { .. } => {}
            Block::Rule => parts.push("---".into()),
        }
    }
    parts.join("\n\n")
}

// ---------------------------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------------------------

/// Callback for a clicked link (already sanitized).
pub type LinkHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// What the renderer needs besides the blocks.
#[derive(Clone)]
pub struct RenderContext {
    pub theme: Theme,
    /// Remote images are loaded only when true.
    pub show_images: bool,
    pub on_link: LinkHandler,
}

// Presentation tables apply their widths at the owning panel. Only flattened
// layouts need a single column width inferred from the text.
pub fn column_width(blocks: &[Block]) -> Option<u16> {
    if let [Block::Panel(panel, inner)] = blocks
        && panel.0.shrink_wrap
    {
        return body_width(inner);
    }
    if blocks.iter().any(|b| matches!(b, Block::Panel(..))) {
        None
    } else {
        body_width(blocks)
    }
}

pub fn body_width(blocks: &[Block]) -> Option<u16> {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Panel(panel, inner) => panel.0.max_width.max(body_width(inner)),
            Block::Table(rows) => rows
                .iter()
                .filter_map(|row| {
                    let mut widest = None;
                    let mut gutters = 0u16;
                    for cell in row {
                        if let [Block::Panel(panel, empty)] = cell.as_slice()
                            && empty.is_empty()
                        {
                            gutters = gutters.saturating_add(panel.0.width.unwrap_or(0));
                        } else {
                            widest = widest.max(body_width(cell));
                        }
                    }
                    widest.map(|w| w.saturating_add(gutters).min(1600))
                })
                .max(),
            Block::Paragraph(spans) | Block::Heading(_, spans) => {
                spans.first()?.style.css.max_width
            }
            _ => None,
        })
        .max()
}

fn background(block: &Block) -> Option<u32> {
    match block {
        Block::Paragraph(spans) | Block::Heading(_, spans) => spans.first()?.style.css.background,
        Block::Image { layout, .. } => layout.background,
        Block::Table(rows) => rows.first()?.first()?.first().and_then(background),
        _ => None,
    }
}

/// Keep each run of matching backgrounds continuous through the gaps between blocks.
pub fn render_body(prefix: &str, blocks: &[Block], ctx: &RenderContext) -> Vec<AnyElement> {
    blocks
        .chunk_by(|a, b| background(a) == background(b))
        .enumerate()
        .map(|(index, group)| {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(SPACE_3)
                .when_some(background(&group[0]), |el, color| {
                    let bg = crate::theme::hex(color);
                    el.bg(bg).text_color(crate::theme::text_on(bg)).p(px(20.))
                })
                .children(render_blocks(&child_id(prefix, index), group, ctx))
                .into_any_element()
        })
        .collect()
}

fn picture(
    image: Img,
    layout: ImageLayout,
    id: ElementId,
    link: Option<&str>,
    ctx: &RenderContext,
) -> AnyElement {
    let image = image
        .max_w_full()
        .when(layout.cover, |el| {
            let ratio =
                f32::from(layout.width.unwrap_or(1)) / f32::from(layout.height.unwrap_or(1).max(1));
            el.aspect_ratio(ratio).object_fit(ObjectFit::Cover)
        })
        .when(layout.round, |el| el.rounded_full())
        .when_some(
            layout
                .height
                .filter(|_| layout.width.is_none() || layout.cover),
            |el, h| el.h(px(f32::from(h))),
        )
        .when_some(layout.width, |el, w| el.w(px(f32::from(w))));
    let image = if let Some(href) = link {
        let href = SharedString::from(href.to_owned());
        let tooltip = href.clone();
        let open = ctx.on_link.clone();
        div()
            .id(id)
            .flex()
            .max_w_full()
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(move |_, window, cx| open(&href, window, cx))
            .child(image)
            .into_any_element()
    } else {
        image.into_any_element()
    };
    div()
        .flex()
        .w_full()
        .when(layout.cover, |el| el.p(px(f32::from(layout.inset))))
        .when(layout.align == Some("center"), |el| el.justify_center())
        .when(layout.align == Some("right"), |el| el.justify_end())
        .child(image)
        .into_any_element()
}

fn box_spacing(el: Div, style: native_css::Style) -> Div {
    let [top, right, bottom, left] = style.padding.map(|n| px(f32::from(n)));
    let [mt, mr, mb, ml] = style.margin.map(|n| px(f32::from(n)));
    el.pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .mt(mt)
        .mr(mr)
        .mb(mb)
        .ml(ml)
}

// A photo-only cell needs its intrinsic width, leaving the rest to the
// neighbouring text. Cover photos remain flexible in multi-column grids.
fn photo_width(cell: &[Block]) -> Option<u16> {
    let [Block::Panel(panel, children)] = cell else {
        return None;
    };
    let [Block::Image { layout, .. }] = children.as_slice() else {
        return None;
    };
    if layout.cover {
        return None;
    }
    let width = layout.width.filter(|w| *w <= 192)?;
    Some(width + u16::from(panel.0.padding[1]) + u16::from(panel.0.padding[3]))
}

// Some templates put the button background on a table cell, others on
// the link itself. Only compact a rounded, single-target action.
fn compact_button(spans: &[Span], outer: Option<native_css::Style>) -> Option<native_css::Style> {
    let first = spans.first()?;
    let href = first.link.as_ref()?;
    let mut css = first.style.css;
    let surface = outer.unwrap_or(css);
    if !surface.paints_background
        || surface.radius == 0
        || css.size.unwrap_or_default() <= 20
        || !spans.iter().all(|span| span.link.as_ref() == Some(href))
    {
        return None;
    }
    css.size = Some(16);
    css.line_height = Some(22);
    css.padding = [10, 22, 10, 22];
    css.width = None;
    css.inline_block = true;
    css.no_decoration = true;
    css.align = Some("center");
    css.radius = surface.radius.min(21);
    css.background = surface.background;
    css.paints_background = true;
    Some(css)
}

fn render_panel(path: &str, panel: Panel, children: &[Block], ctx: &RenderContext) -> AnyElement {
    let style = panel.0;
    if style.paints_background && style.radius > 0 {
        let mut content = children;
        while let [Block::Panel(_, inner)] = content {
            content = inner;
        }
        if let [Block::Paragraph(label)] = content
            && let Some(css) = compact_button(label, Some(style))
        {
            let mut spans = label.clone();
            spans[0].style.css = css;
            return render_spans(
                ElementId::Name(path.to_owned().into()),
                &spans,
                TEXT_MD,
                ctx,
            );
        }
    }
    // A button with its own compact layout needs the parent to keep
    // the available width so the label can centre itself.
    let compact = style.inline_flex
        || match children {
            [Block::Paragraph(spans)] if compact_button(spans, None).is_none() => {
                spans.first().is_some_and(|s| s.style.css.inline_block)
                    || (style.radius > 0 && style.size.is_some_and(|n| n <= 12))
            }
            _ => false,
        };
    let mut el = box_spacing(div().flex().flex_col().min_w(px(0.)).max_w_full(), style)
        .when_some(
            style.background.filter(|_| style.paints_background),
            |el, c| {
                let bg = crate::theme::hex(c);
                el.bg(bg).text_color(crate::theme::text_on(bg))
            },
        )
        .when_some(style.border, |el, c| {
            el.border_1().border_color(crate::theme::hex(c))
        })
        .when(style.radius > 0, |el| {
            el.rounded(px(f32::from(style.radius))).overflow_hidden()
        });
    // Inline badges and small icons share a line with their label.
    if let [a, b] = children
        && let (Block::Paragraph(_), Block::Image { layout, .. })
        | (Block::Image { layout, .. }, Block::Paragraph(_)) = (a, b)
        && layout.height.is_some_and(|h| h <= 18)
    {
        let mut items = render_blocks(path, children, ctx);
        if matches!(b, Block::Image { .. }) {
            items.reverse();
        }
        let icon = items.remove(0);
        let text = items.remove(0);
        let icon = div()
            .flex_shrink_0()
            .w(px(f32::from(layout.width.or(layout.height).unwrap_or(16))))
            .child(icon);
        let mut row = el.flex_row().items_center().gap(px(4.));
        row = if matches!(a, Block::Image { .. }) {
            row.child(icon).child(text)
        } else {
            row.child(text).child(icon)
        };
        return row.into_any_element();
    }
    if style.spans_rows {
        el = el.relative();
    }
    if style.float_right {
        el = el
            .self_end()
            .when_some(style.width, |el, w| el.w(px(f32::from(w))));
    }
    if style.radius == u8::MAX && children.is_empty() {
        el = el.absolute().top(px(0.)).right(px(0.)).rounded_full();
    }
    if !children.is_empty()
        && let Some(h) = style.height
    {
        el = el.min_h(px(f32::from(h.min(200)))).justify_center();
    }
    if children.is_empty() {
        el = el.h(px(f32::from(style.height.unwrap_or(0).min(96))));
    }
    if compact {
        el = match style.align {
            Some("center") => el.self_center(),
            Some("right") => el.self_end(),
            _ => el.self_start(),
        };
    } else if let Some(width) = style.width.filter(|w| *w >= 320) {
        el = el.w_full().max_w(px(f32::from(width))).mx_auto();
    }
    // A small foreground icon in a photo cell sits over the background.
    if let [
        Block::Image { layout: back, .. },
        Block::Image { layout: badge, .. },
    ] = children
        && back.cover
        && badge.width.is_some_and(|w| w <= 48)
    {
        return el
            .relative()
            .children(render_blocks(path, &children[..1], ctx))
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .children(render_blocks(&format!("{path}.badge"), &children[1..], ctx)),
            )
            .into_any_element();
    }
    el.children(render_blocks(path, children, ctx))
        .into_any_element()
}

fn render_spans(id: ElementId, spans: &[Span], size: Pixels, ctx: &RenderContext) -> AnyElement {
    let t = &ctx.theme;
    let base = compact_button(spans, None)
        .or_else(|| spans.first().map(|s| s.style.css))
        .unwrap_or_default();
    let size = base.size.map_or(size, |n| px(f32::from(n)));
    let height = base
        .line_height
        .map_or(size * 1.6, |n| px(f32::from(n)).max(size));
    let mut text = String::new();
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut links: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let range = start..text.len();
        let mut style = HighlightStyle::default();
        let css = span.style.css;
        style.color = css.color.map(crate::theme::hex);
        if css.background != base.background {
            style.background_color = css.background.map(crate::theme::hex);
        }
        if span.style.bold || css.bold {
            style.font_weight = Some(FontWeight::SEMIBOLD);
        }
        if span.style.italic || css.italic {
            style.font_style = Some(FontStyle::Italic);
        }
        if span.style.code {
            style.background_color = Some(t.hover);
        }
        if css.underline || span.style.underline || (span.link.is_some() && !css.no_decoration) {
            style.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(if span.link.is_some() {
                    t.accent.alpha(0.5)
                } else {
                    t.text
                }),
                wavy: false,
            });
        }
        if let Some(href) = &span.link {
            style.color.get_or_insert(t.accent);
            links.push((range.clone(), href.clone()));
        }
        if style != HighlightStyle::default() && !range.is_empty() {
            highlights.push((range, style));
        }
    }
    let button = if base.inline_block
        && let Some((_, href)) = links.first()
        && spans.iter().all(|span| span.link.as_ref() == Some(href))
    {
        Some(href.clone())
    } else {
        None
    };
    let styled = StyledText::new(text).with_highlights(highlights);
    let ranges: Vec<std::ops::Range<usize>> =
        links.iter().map(|(range, _)| range.clone()).collect();
    let hrefs: Rc<Vec<String>> = Rc::new(links.into_iter().map(|(_, href)| href).collect());
    let on_link = ctx.on_link.clone();
    let click_hrefs = hrefs.clone();
    let tooltip_ranges = ranges.clone();
    let mut row = div().text_size(size).line_height(height);
    if let Some(family) = base.family {
        row = row.font_family(family);
    }
    if let Some(bg) = base.background.filter(|_| base.paints_background) {
        row = row
            .bg(crate::theme::hex(bg))
            .text_color(crate::theme::text_on(crate::theme::hex(bg)));
    }
    row = box_spacing(row, base);
    if base.radius > 0 {
        row = row.rounded(px(f32::from(base.radius)));
    }
    row = match base.align {
        Some("center") => row.text_center(),
        Some("right") => row.text_right(),
        _ => row,
    };
    // A single inline-block link owns its whole padded box. Keep the text
    // renderer for mixed runs so adjacent links still have distinct targets.
    if let Some(href) = button {
        let tooltip = SharedString::from(href.clone());
        row = match base.align {
            Some("center") => row.self_center(),
            Some("right") => row.self_end(),
            _ => row.self_start(),
        };
        return row
            .when_some(base.width, |el, width| {
                el.w(px(f32::from(width))).max_w_full()
            })
            .when_some(base.border, |el, color| {
                el.border_1().border_color(crate::theme::hex(color))
            })
            .id(id)
            .cursor_pointer()
            .child(styled)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(move |_, window, cx| on_link(&href, window, cx))
            .into_any_element();
    }
    row.child(
        InteractiveText::new(id, styled)
            .on_click(ranges, move |index, window, cx| {
                if let Some(href) = click_hrefs.get(index) {
                    on_link(href, window, cx);
                }
            })
            .tooltip(move |index, window, cx| {
                let position = tooltip_ranges
                    .iter()
                    .position(|range| range.contains(&index))?;
                let href = hrefs.get(position)?.clone();
                Some(Tooltip::new(SharedString::from(href)).build(window, cx))
            }),
    )
    .into_any_element()
}

fn child_id(prefix: &str, index: usize) -> String {
    format!("{prefix}.{index}")
}

/// Renders blocks; `prefix` keeps element ids unique per message.
pub fn render_blocks(prefix: &str, blocks: &[Block], ctx: &RenderContext) -> Vec<AnyElement> {
    let t = &ctx.theme;
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let path = child_id(prefix, index);
            let id = ElementId::Name(path.clone().into());
            match block {
                Block::Panel(panel, children) => render_panel(&path, *panel, children, ctx),
                Block::Paragraph(spans) => render_spans(id, spans, TEXT_MD, ctx),
                Block::Heading(level, spans) => {
                    let size = match level {
                        1 => TEXT_XL,
                        2 => TEXT_LG,
                        _ => TEXT_MD,
                    };
                    div()
                        .pt(SPACE_1)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(render_spans(id, spans, size, ctx))
                        .into_any_element()
                }
                Block::List(items) => div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_1)
                    .children(items.iter().enumerate().map(|(item_index, item)| {
                        let marker = item.number.map_or("•".to_owned(), |n| format!("{n}."));
                        let item_id = ElementId::Name(child_id(&path, item_index).into());
                        div()
                            .flex()
                            .flex_row()
                            .gap(SPACE_2)
                            .pl(px(12. + item.depth as f32 * 18.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .min_w(px(14.))
                                    .text_size(TEXT_MD)
                                    .line_height(TEXT_MD * 1.6)
                                    .text_color(t.text_muted)
                                    .child(marker),
                            )
                            .child(div().flex_1().min_w(px(0.)).child(render_spans(
                                item_id,
                                &item.spans,
                                TEXT_MD,
                                ctx,
                            )))
                    }))
                    .into_any_element(),
                Block::Quote(inner) => div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_2)
                    .pl(SPACE_3)
                    .border_l_2()
                    .border_color(t.border)
                    .text_color(t.text_muted)
                    .children(render_blocks(&path, inner, ctx))
                    .into_any_element(),
                // Mail tables are layout grids: no borders the sender didn't draw.
                Block::Table(rows) => div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .children(rows.iter().enumerate().map(|(row_index, row)| {
                        let row_path = child_id(&path, row_index);
                        div().flex().flex_row().children(row.iter().enumerate().map(
                            |(cell_index, cell)| {
                                let panel = match cell.first() {
                                    Some(Block::Panel(panel, _)) => Some(panel.0),
                                    _ => None,
                                };
                                let width = panel
                                    .and_then(|s| s.width)
                                    .filter(|w| *w < 320)
                                    .or_else(|| photo_width(cell));
                                div()
                                    .flex()
                                    .flex_col()
                                    .map(|el| match width {
                                        Some(w) => el
                                            .w(px(f32::from(w)))
                                            .max_w(relative(if w >= 240 { 0.8 } else { 0.45 })),
                                        None => el.flex_1(),
                                    })
                                    .min_w(px(0.))
                                    .when(panel.is_some_and(|s| !s.top), |el| el.justify_center())
                                    .when(panel.is_none(), |el| {
                                        el.gap(SPACE_1).px(SPACE_2).py(SPACE_1)
                                    })
                                    .children(render_blocks(
                                        &child_id(&row_path, cell_index),
                                        cell,
                                        ctx,
                                    ))
                            },
                        ))
                    }))
                    .into_any_element(),
                Block::Preformatted(text) => div()
                    .p(SPACE_3)
                    .rounded(RADIUS_MD)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_subtle)
                    .text_size(TEXT_SM)
                    .font_family("monospace")
                    .child(text.clone())
                    .into_any_element(),
                // Inline (`cid:`) pictures resolved to stored attachments: local, always shown.
                Block::Image {
                    src, layout, link, ..
                } if crate::attachments::is_inline_file(src) => picture(
                    img(std::path::PathBuf::from(src)),
                    *layout,
                    id,
                    link.as_deref(),
                    ctx,
                ),
                Block::Image {
                    src,
                    alt,
                    layout,
                    link,
                } => {
                    // Unavailable images keep their accessible text in the sender's palette.
                    let label = SharedString::from(alt.clone());
                    let fallback = layout
                        .background
                        .map(|c| crate::theme::text_on(crate::theme::hex(c)))
                        .unwrap_or(t.text_muted);
                    let placeholder = move || {
                        div()
                            .min_w(px(0.))
                            .max_w_full()
                            .overflow_hidden()
                            .text_center()
                            .text_size(TEXT_SM)
                            .text_color(fallback)
                            .when(!label.is_empty(), |el| el.child(label.clone()))
                            .into_any_element()
                    };
                    if ctx.show_images && is_remote(src) {
                        let source = remote_url(src);
                        // Pictures that fail to load keep their alt text.
                        picture(
                            img(source).with_fallback(placeholder),
                            *layout,
                            id,
                            link.as_deref(),
                            ctx,
                        )
                    } else {
                        placeholder()
                    }
                }
                Block::Rule => div()
                    .h(px(1.))
                    .my(SPACE_1)
                    .bg(t.border_subtle)
                    .into_any_element(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would pull in gpui's `test` macro through `use gpui::*`.
    use super::{
        Block, PageColors, cid_references, has_own_colors, has_remote_images, on_white, parse,
        parse_plain, plain_page, sent_html, to_text, url_runs, with_app_colors,
    };

    #[test]
    fn plain_text_wrapped_by_the_parser_is_not_html() {
        assert_eq!(
            sent_html(Some("<html><body>Hi &lt;3<br/>Bye</body></html>")),
            None
        );
        assert_eq!(sent_html(Some("  ")), None);
        assert_eq!(sent_html(Some("<p>Hi</p>")), Some("<p>Hi</p>"));
        let real = "<html><body><b>Hi</b></body></html>";
        assert_eq!(sent_html(Some(real)), Some(real));
    }

    #[test]
    fn finds_cid_references() {
        let html = r#"<img src="cid:logo@x"><td style="background:url(cid:bg.png)">cid: text<img src=CID:hero>"#;
        assert_eq!(cid_references(html), ["logo@x", "bg.png", "hero"]);
    }

    fn text(blocks: &[Block]) -> String {
        to_text(blocks)
    }

    #[test]
    fn layout_keeps_sender_column_across_image_and_paragraphs() {
        let blocks = parse(
            r##"<table width="600" bgcolor="#fff"><tr><td><p>Hello</p>
            <img src="https://example.org/logo"><p>Welcome</p></td></tr></table>"##,
        );
        assert_eq!(super::body_width(&blocks), Some(600));
        assert!(
            blocks
                .iter()
                .all(|block| super::background(block) == Some(0xffffff))
        );
        assert_eq!(super::body_width(&parse("<p>Plain</p>")), None);
    }

    #[test]
    fn mixed_backgrounds_preserve_column_and_logo_size() {
        let blocks = parse(
            r##"<table width="600"><tr><td bgcolor="#fff"><p>Body</p></td></tr></table>
            <div style="background-color:#eee;text-align:center"><img width="168px" src="cid:logo"><p>Footer</p></div>"##,
        );
        assert_eq!(super::body_width(&blocks), Some(600));
        let Block::Image { layout, .. } = &blocks[1] else {
            panic!("missing logo")
        };
        assert_eq!(layout.width, Some(168));
        assert_eq!(layout.align, Some("center"));
        assert_eq!(layout.background, Some(0xeeeeee));
    }

    #[test]
    fn presentation_cells_keep_spacing_and_nested_button_styles() {
        let blocks = parse(
            r##"<table role="presentation" style="max-width:600px">
            <tr><td style="padding:30px 44px 36px;background:#141b28">
            <img src="https://example.org/banner.png" width="600">
            <table role="presentation" align="center"><tr>
            <td bgcolor="#a3ea2a" style="border-radius:8px">
            <a href="https://example.org" style="display:inline-block;padding:14px 30px;text-decoration:none">Read</a>
            </td></tr></table></td></tr></table>"##,
        );
        assert!(has_remote_images(&blocks));
        assert_eq!(super::body_width(&blocks), Some(600));
        assert_eq!(text(&blocks), "Read");
        let Block::Panel(_, rows) = &blocks[0] else {
            panic!("table")
        };
        let Block::Panel(cell, inner) = &rows[0] else {
            panic!("cell")
        };
        assert_eq!(cell.0.padding, [30, 44, 36, 44]);
        let Block::Panel(_, button) = &inner[1] else {
            panic!("button table")
        };
        let Block::Panel(button, content) = &button[0] else {
            panic!("button")
        };
        assert_eq!(button.0.radius, 8);
        assert_eq!(button.0.align, Some("center"));
        let Block::Paragraph(label) = &content[0] else {
            panic!("label")
        };
        assert_eq!(label[0].style.css.padding, [14, 30, 14, 30]);
        assert!(label[0].style.css.inline_block && label[0].style.css.no_decoration);
    }

    #[test]
    fn nested_cards_own_their_fill_and_image_links_are_sanitized() {
        let blocks = parse(
            r##"<table role="presentation" bgcolor="#111"><tr><td align="center">
            <table role="presentation"><tr><td><p>Title</p>
            <a href="https://example.org"><img src="cid:test"></a>
            <a href="javascript:void(0)"><img src="cid:test2"></a></td></tr></table>
            </td></tr></table>"##,
        );
        let Block::Panel(outer, row) = &blocks[0] else {
            panic!()
        };
        assert!(outer.0.paints_background);
        let Block::Panel(_, inner) = &row[0] else {
            panic!()
        };
        let Block::Panel(_, rows) = &inner[0] else {
            panic!()
        };
        let Block::Panel(cell, contents) = &rows[0] else {
            panic!()
        };
        assert!(!cell.0.paints_background);
        assert_eq!(cell.0.align, None);
        assert!(
            matches!(&contents[1], Block::Image{link:Some(link),..} if link=="https://example.org")
        );
        assert!(matches!(&contents[2], Block::Image { link: None, .. }));
    }

    #[test]
    fn auto_table_fits_intrinsic_grid_and_outer_gutters() {
        let photo = r#"<td><div style="width:130px;padding:0 2.5px 5px 2.5px;;background:url(https://example.org/a.jpg) center / cover;height:162px;margin:1px"></div></td>"#;
        let blocks = parse(&format!(
            r#"<table role="presentation" align="center"><tr>
            <td width="16"></td><td><table role="presentation" width="394"><tr>
            <td><table role="presentation" width="394"><tr>{}</tr></table></td>
            </tr></table></td><td width="16"></td></tr></table>"#,
            photo.repeat(3)
        ));
        assert_eq!(super::column_width(&blocks), Some(446));
    }

    #[test]
    fn background_photos_keep_dimensions_links_and_privacy_controls() {
        let blocks = parse(
            r#"<a href="https://example.org/post"><div style="width:130px;;background:url('https://cdn.example/a.jpg?x=1&amp;y=2') no-repeat center / cover;height:162px;margin:1px"><img width="18" src="cid:icon"></div></a>"#,
        );
        assert!(has_remote_images(&blocks));
        let Block::Image {
            src, layout, link, ..
        } = &blocks[0]
        else {
            panic!()
        };
        assert_eq!(src, "https://cdn.example/a.jpg?x=1&y=2");
        assert_eq!(link.as_deref(), Some("https://example.org/post"));
        assert!(layout.cover);
        assert_eq!((layout.width, layout.height), (Some(130), Some(162)));
        assert_eq!(blocks.len(), 2);
        for src in [
            "javascript:alert(1)",
            "file:///tmp/private",
            "data:text/html,test",
        ] {
            assert!(super::background_src(&format!("background:url({src})")).is_none());
        }
        assert!(parse(r#"<div style="width:1px;height:1px;background:url(https://example.org/pixel)"></div>"#).is_empty());
    }

    #[test]
    fn nested_boxes_preserve_padding_without_repeating_it_on_text() {
        let blocks = parse(
            r#"<div style="max-width:600px;padding:24px;border:1px solid red"><span style="display:block">Title</span><span style="display:block">Body</span><div style="padding:8px">Footer</div></div>"#,
        );
        let [Block::Panel(panel, children)] = blocks.as_slice() else {
            panic!()
        };
        assert_eq!(panel.0.padding, [24; 4]);
        assert_eq!(panel.0.border, Some(0xff0000));
        assert_eq!(children.len(), 3);
        assert_eq!(text(&blocks), "Title\n\nBody\n\nFooter");
        let Block::Panel(_, footer) = &children[2] else {
            panic!()
        };
        let Block::Paragraph(spans) = &footer[0] else {
            panic!()
        };
        assert_eq!(spans[0].style.css.padding, [0; 4]);
    }

    #[test]
    fn button_inside_link_keeps_its_width_and_alignment() {
        let blocks = parse(
            r#"<a href="https://example.org"><div style="width:200px;background:blue;margin:auto;text-align:center">Open</div></a>"#,
        );
        let [Block::Paragraph(spans)] = blocks.as_slice() else {
            panic!()
        };
        assert!(spans[0].style.css.inline_block);
        assert_eq!(spans[0].style.css.width, Some(200));
        assert_eq!(spans[0].style.css.align, Some("center"));
    }

    #[test]
    fn avatar_cells_leave_space_for_text_and_keep_round_corners() {
        let blocks = parse(
            r#"<table role="presentation"><tr><td><img width="90" height="90" style="border-radius:50%" src="cid:test"></td><td>Profile</td></tr></table>"#,
        );
        let [Block::Panel(_, table)] = blocks.as_slice() else {
            panic!()
        };
        let Block::Table(rows) = &table[0] else {
            panic!()
        };
        assert_eq!(super::photo_width(&rows[0][0]), Some(90));
        assert_eq!(super::photo_width(&rows[0][1]), None);
        let Block::Panel(_, children) = &rows[0][0][0] else {
            panic!()
        };
        assert!(matches!(&children[0],Block::Image{layout,..} if layout.round));
    }

    #[test]
    fn compact_actions_support_cell_and_link_backgrounds() {
        let blocks = parse(
            r#"<a href="https://example.org"><div style="background:black;max-width:600px;font-size:28px;line-height:42px;border-radius:36px;padding:15px 0">Details</div></a>"#,
        );
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!()
        };
        let mut label = spans.clone();
        let surface = label[0].style.css;
        let direct = super::compact_button(&label, None).unwrap();
        assert_eq!(direct.line_height, Some(22));
        assert_eq!(direct.padding, [10, 22, 10, 22]);
        assert_eq!(direct.width, None);
        label[0].style.css.paints_background = false;
        assert!(super::compact_button(&label, None).is_none());
        assert_eq!(super::compact_button(&label, Some(surface)), Some(direct));
        label[0].link = None;
        assert!(super::compact_button(&label, Some(surface)).is_none());
    }

    #[test]
    fn responsive_mail_uses_available_pane_width() {
        let html = r#"<style>@media screen and (max-width:480px) {
            .title {font-size:32px !important; padding-left:20px !important}
        }</style><p class="title" style="font-size:42px;padding:30px 44px">Title</p>"#;
        for (width, size, left) in [(380, 32, 20), (600, 42, 44)] {
            let blocks = super::parse_at_width(html, width);
            let Block::Paragraph(spans) = &blocks[0] else {
                panic!()
            };
            assert_eq!(spans[0].style.css.size, Some(size));
            assert_eq!(spans[0].style.css.padding[3], left);
        }
    }

    #[test]
    fn native_renderer_applies_embedded_and_inline_styles() {
        let blocks = parse(
            r#"<head><style>.box p {color:#135; font-size:22px; text-align:center}
            .hide {display:none}</style></head><div class="box"><p>Hello <span style="color:#ff6600;font-weight:700">world</span></p>
            <p class="hide">hidden</p></div><p>Next</p>"#,
        );
        assert_eq!(text(&blocks), "Hello world\n\nNext");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!()
        };
        assert_eq!(spans[0].style.css.color, Some(0x113355));
        assert_eq!(spans[1].style.css.color, Some(0xff6600));
        assert_eq!(spans[1].style.css.size, Some(22));
        assert!(spans[1].style.css.bold);
        let Block::Paragraph(last) = &blocks[1] else {
            panic!()
        };
        assert_eq!(last[0].style.css.color, None);
    }

    #[test]
    fn drops_scripts_styles_and_unsafe_links() {
        let blocks = parse(
            "<html><head><style>p{color:red}</style><title>x</title></head><body>\
             <script>alert(1)</script><p onclick=\"evil()\">Hello <b>world</b></p>\
             <a href=\"javascript:alert(1)\">bad</a> <a href='https://ok.example/x'>good</a>\
             </body></html>",
        );
        assert_eq!(text(&blocks), "Hello world\n\nbad good");
        let Block::Paragraph(spans) = &blocks[1] else {
            panic!("expected a paragraph");
        };
        assert!(
            spans
                .iter()
                .all(|span| span.link.as_deref() != Some("javascript:alert(1)"))
        );
        assert!(
            spans
                .iter()
                .any(|span| span.link.as_deref() == Some("https://ok.example/x"))
        );
        let Block::Paragraph(first) = &blocks[0] else {
            panic!("expected a paragraph");
        };
        assert!(
            first
                .iter()
                .any(|span| span.style.bold && span.text == "world")
        );
    }

    #[test]
    fn structure_headings_lists_quotes_tables() {
        let blocks = parse(
            "<h1>Title</h1><ul><li>One</li><li>Two<ol><li>Sub</li></ol></li></ul>\
             <blockquote><p>Quoted &amp; kept</p></blockquote>\
             <table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>\
             <table><tr><td><p>Layout</p></td></tr></table>",
        );
        assert!(matches!(blocks[0], Block::Heading(1, _)));
        let Block::List(items) = &blocks[1] else {
            panic!("expected a list");
        };
        assert_eq!(items.len(), 3);
        assert_eq!((items[2].depth, items[2].number), (1, Some(1)));
        assert!(matches!(&blocks[2], Block::Quote(inner) if text(inner) == "Quoted & kept"));
        assert!(matches!(&blocks[3], Block::Table(rows) if rows.len() == 2 && rows[0].len() == 2));
        assert!(matches!(&blocks[4], Block::Paragraph(_)));
        assert_eq!(text(&blocks[4..]), "Layout");
    }

    #[test]
    fn images_tracking_pixels_and_entities() {
        let blocks = parse(
            "<p>Hi&nbsp;there &#8212; &#x41;</p><img src=\"https://cdn.example/a.png\" alt=\"Logo\">\
             <img src=\"https://t.example/p.gif\" width=\"1\" height=\"1\"><img src=\"cid:part1\">",
        );
        assert_eq!(text(&blocks[..1]), "Hi\u{a0}there — A");
        assert_eq!(
            blocks[1],
            Block::Image {
                src: "https://cdn.example/a.png".into(),
                alt: "Logo".into(),
                link: None,
                layout: Default::default()
            }
        );
        assert_eq!(blocks.len(), 3);
        assert!(has_remote_images(&blocks));
        assert!(!has_remote_images(&blocks[2..]));
    }

    #[test]
    fn colspan_keeps_columns_aligned() {
        let blocks = parse(
            "<table><tr><th>Item</th><th>Qty</th><th>Price</th></tr>\
             <tr><td colspan=\"2\">Total</td><td>9 EUR</td></tr></table>",
        );
        let Some(Block::Table(rows)) = blocks.first() else {
            panic!("expected a table: {blocks:?}");
        };
        assert_eq!(rows[1].len(), 3);
        assert_eq!(text(&rows[1][2]), "9 EUR");
    }

    #[test]
    fn hidden_preheaders_are_skipped() {
        let blocks = parse(
            "<div style=\"display: none; max-height:0\">Preheader <div>nested</div> text</div>\
             <p>Visible</p><span hidden>secret</span><p style=\"mso-hide:all\">mso</p>\
             <img style=\"display:none\" src=\"https://x/y.png\"><p>End</p>",
        );
        assert_eq!(text(&blocks), "Visible\n\nEnd");
    }

    #[test]
    fn tolerates_broken_markup() {
        let blocks = parse("<p>Open <b>bold <i>both</p><div>after</div><p>tail <");
        assert_eq!(text(&blocks), "Open bold both\n\nafter\n\ntail <");
        assert!(parse("<").len() == 1);
        assert!(parse("<div").is_empty());
        assert!(parse("").is_empty());
    }

    #[test]
    fn plain_page_escapes_links_and_quotes() {
        let colors = PageColors {
            background: "#111".into(),
            text: "#eee".into(),
            muted: "#999".into(),
            link: "#39f".into(),
            border: "#333".into(),
            dark: true,
        };
        let page = plain_page(
            "Hi <b>&</b> see https://ex.example/a?b=1&c=2.\n> quoted\n>> deeper\nBye",
            &colors,
        );
        assert!(page.contains("Hi &lt;b&gt;&amp;&lt;/b&gt; see "));
        assert!(page.contains(
            "<a href=\"https://ex.example/a?b=1&amp;c=2\">https://ex.example/a?b=1&amp;c=2</a>."
        ));
        assert!(page.contains("<blockquote>quoted\n&gt; deeper\n</blockquote>Bye"));
        assert!(page.contains("background:#111"));
        assert!(page.contains("color-scheme:dark"));
        assert!(!page.contains("<b>"));
    }

    #[test]
    fn own_colors_are_detected() {
        assert!(!has_own_colors(
            r#"<div dir="ltr">Hi, the color of money</div>"#
        ));
        assert!(!has_own_colors(
            r#"<meta name="color-scheme" content="light dark"><p>Background info</p>"#
        ));
        assert!(has_own_colors(r#"<span style="COLOR : #000">x</span>"#));
        assert!(has_own_colors(r#"<font color="red">x</font>"#));
        assert!(has_own_colors(r##"<table bgcolor="#fff">"##));
        assert!(has_own_colors(r#"<td style="background-image:url(x)">"#));
        assert!(has_own_colors(r#"<body background="x.gif">"#));
    }

    #[test]
    fn app_colors_go_after_the_doctype() {
        let colors = PageColors {
            background: "#202124".into(),
            text: "#eee".into(),
            muted: "#999".into(),
            link: "#39f".into(),
            border: "#333".into(),
            dark: true,
        };
        let page = with_app_colors("  <!DOCTYPE html><meta x><p>Hi</p>", &colors);
        assert!(page.starts_with("  <!DOCTYPE html><style>:root{color-scheme:dark;}"));
        assert!(page.contains("html,body{background:#202124;color:#eee;}"));
        assert!(page.ends_with("</style><meta x><p>Hi</p>"));
        let sender = "<style>html{font-family:Georgia}</style><p>Hello</p>";
        let page = with_app_colors(sender, &colors);
        assert!(page.contains(":where(html){font-family:"));
        assert!(page.ends_with(sender));
        assert!(with_app_colors("<p>Hi</p>", &colors).starts_with("<style>"));
    }

    #[test]
    fn white_paper_goes_after_the_doctype_and_yields_to_the_sender() {
        let page = on_white("<!doctype html><body bgcolor=\"#eee\">x</body>");
        assert!(page.starts_with("<!doctype html><style>:where(body:not([bgcolor],[background]))"));
        assert!(page.contains("{background-color:#fff;}"));
        assert!(page.contains("</style><body bgcolor"));
    }

    #[test]
    fn url_runs_split_text_and_links() {
        assert_eq!(
            url_runs("a http://x.y/z, b"),
            [("a ", false), ("http://x.y/z", true), (", b", false)]
        );
        assert_eq!(url_runs("no link"), [("no link", false)]);
        assert_eq!(url_runs("http://"), [("http://", false)]);
    }

    #[test]
    fn plain_text_quotes_and_links() {
        let blocks =
            parse_plain("Hi Ada,\nsee https://example.com/doc.\n\n> earlier\n> message\n\nBye");
        assert_eq!(blocks.len(), 3);
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("expected a paragraph");
        };
        assert!(
            spans
                .iter()
                .any(|span| span.link.as_deref() == Some("https://example.com/doc"))
        );
        assert!(matches!(&blocks[1], Block::Quote(inner) if text(inner) == "earlier\nmessage"));
    }
}
