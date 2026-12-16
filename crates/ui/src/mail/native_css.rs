//! CSS for native mail rendering. Only visual properties are interpreted.
//! No URLs, external stylesheets, scripts, or fonts are fetched.
use std::cell::Cell;

use super::attr;
use simplecss::{AttributeOperator, DeclarationTokenizer, Element, PseudoClass, StyleSheet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Style {
    pub color: Option<u32>,
    pub family: Option<&'static str>,
    pub background: Option<u32>,
    // Ancestor colour informs contrast, but only the owner paints the background.
    pub paints_background: bool,
    pub size: Option<u8>,
    pub width: Option<u16>,
    pub max_width: Option<u16>,
    pub line_height: Option<u8>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: Option<&'static str>,
    pub hidden: bool,
    pub padding: [u8; 4],
    pub margin: [u8; 4],
    pub inline_block: bool,
    pub inline_flex: bool,
    pub max_height: Option<u16>,
    pub block: bool,
    pub table_align: Option<&'static str>,
    pub shrink_wrap: bool,
    pub top: bool,
    pub spans_rows: bool,
    pub float_right: bool,
    pub border: Option<u32>,
    pub height: Option<u16>,
    pub no_decoration: bool,
    pub radius: u8,
}

fn color(value: &str) -> Option<u32> {
    match value {
        "white" => Some(0xffffff),
        "black" => Some(0),
        "red" => Some(0xff0000),
        "blue" => Some(0xff),
        _ if value.starts_with("rgb(") || value.starts_with("rgba(") => {
            let mut parts = value.split_once('(')?.1.trim_end_matches(')').split(',');
            let mut channel = || parts.next()?.trim().parse::<u8>().ok().map(u32::from);
            Some(channel()? << 16 | channel()? << 8 | channel()?)
        }
        _ => {
            let hex = value.strip_prefix('#')?;
            let n = u32::from_str_radix(hex, 16).ok()?;
            match hex.len() {
                6 => Some(n),
                3 => Some(((n & 0xf00) << 8 | (n & 0xf0) << 4 | (n & 0xf)) * 17),
                _ => None,
            }
        }
    }
}

fn px(value: &str) -> Option<u8> {
    let v = value.strip_suffix("px")?.parse::<f32>().ok()?;
    (0.0..=255.).contains(&v).then_some(v.round() as u8)
}

fn edges(value: &str) -> Option<[u8; 4]> {
    let mut values = [0; 4];
    let mut count = 0;
    for part in value.split_whitespace() {
        *values.get_mut(count)? = match part {
            "0" | "auto" => 0,
            _ => px(part)?.min(64),
        };
        count += 1;
    }
    let [a, b, c, d] = values;
    match count {
        1 => Some([a; 4]),
        2 => Some([a, b, a, b]),
        3 => Some([a, b, c, b]),
        4 => Some([a, b, c, d]),
        _ => None,
    }
}

impl Style {
    fn apply(&mut self, name: &str, value: &str) {
        let value = value.trim();
        match name {
            "font-weight" => {
                self.bold = matches!(value, "bold" | "bolder" | "600" | "700" | "800" | "900")
            }
            "font-style" => self.italic = matches!(value, "italic" | "oblique"),
            "text-decoration" | "text-decoration-line" => {
                self.underline = value.contains("underline");
                self.no_decoration = value == "none";
            }
            "max-height" => {
                self.max_height = value
                    .strip_suffix("px")
                    .and_then(|v| v.parse::<u16>().ok())
                    .filter(|h| (1..=2048).contains(h))
            }
            "height" => {
                self.height = value
                    .strip_suffix("px")
                    .and_then(|v| v.parse::<u16>().ok())
                    .filter(|h| (1..=2048).contains(h))
            }
            "font-family" => self.family = crate::theme::mail_font(value),
            "max-width" | "width" => {
                if let Some(width @ 1..=4096) =
                    value.strip_suffix("px").and_then(|v| v.parse::<u16>().ok())
                {
                    self.width = Some(width);
                    if (320..=1600).contains(&width) {
                        self.max_width = Some(self.max_width.map_or(width, |old| old.min(width)));
                    }
                }
            }
            "font-size" => {
                if let Some(size) = px(value) {
                    self.size = Some(size.clamp(10, 48));
                }
            }
            "line-height" => {
                self.line_height = px(value).map(|h| h.min(80)).or_else(|| {
                    let ratio = value.parse::<f32>().ok()?;
                    (0.8..=3.)
                        .contains(&ratio)
                        .then_some((ratio * f32::from(self.size.unwrap_or(16))).round() as u8)
                });
            }
            "color" => self.color = color(value).or(self.color),
            "background" | "background-color" => {
                if let Some(bg) = value
                    .split_whitespace()
                    .next()
                    .and_then(color)
                    .or_else(|| color(value))
                {
                    self.background = Some(bg);
                    self.paints_background = true;
                }
            }
            "padding" => self.padding = edges(value).unwrap_or(self.padding),
            "padding-top" => self.padding[0] = px(value).unwrap_or(0).min(64),
            "padding-bottom" => self.padding[2] = px(value).unwrap_or(0).min(64),
            "padding-left" => self.padding[3] = px(value).unwrap_or(0).min(64),
            "padding-right" => self.padding[1] = px(value).unwrap_or(0).min(64),
            "margin" => self.margin = edges(value).unwrap_or(self.margin),
            "margin-top" => {
                self.margin[0] = px(value)
                    .or_else(|| value.parse().ok())
                    .unwrap_or(0)
                    .min(64)
            }
            "margin-bottom" => {
                self.margin[2] = px(value)
                    .or_else(|| value.parse().ok())
                    .unwrap_or(0)
                    .min(64)
            }
            "border" => self.border = value.split_whitespace().find_map(color),
            "float" => self.float_right = value == "right",
            "border-radius" if value == "50%" => self.radius = u8::MAX,
            "border-radius" => {
                self.radius = value
                    .split_whitespace()
                    .next()
                    .and_then(px)
                    .unwrap_or(0)
                    .min(24)
            }
            "text-align" => {
                self.align = match value {
                    "center" => Some("center"),
                    "right" => Some("right"),
                    "left" => Some("left"),
                    _ => None,
                }
            }
            "display" => {
                self.hidden = value == "none";
                self.block = value == "block";
                self.inline_flex = value == "inline-flex";
                self.inline_block = value == "inline-block";
            }
            "opacity" if value.parse::<f32>() == Ok(0.) => self.hidden = true,
            "visibility" if value == "hidden" => self.hidden = true,
            _ => {}
        }
    }
}

struct Node<'a> {
    name: &'a str,
    attrs: &'a [(String, String)],
    style: Style,
}

struct Path<'a> {
    nodes: &'a [Node<'a>],
    budget: &'a Cell<usize>,
}

impl Element for Path<'_> {
    fn parent_element(&self) -> Option<Self> {
        if self.nodes.len() <= 1 || self.budget.get() == 0 {
            return None;
        }
        self.budget.set(self.budget.get() - 1);
        Some(Self {
            nodes: &self.nodes[..self.nodes.len() - 1],
            budget: self.budget,
        })
    }
    fn prev_sibling_element(&self) -> Option<Self> {
        None
    }
    fn has_local_name(&self, name: &str) -> bool {
        self.nodes
            .last()
            .is_some_and(|node| node.name.eq_ignore_ascii_case(name))
    }
    fn attribute_matches(&self, name: &str, op: AttributeOperator<'_>) -> bool {
        self.nodes
            .last()
            .and_then(|node| attr(node.attrs, name))
            .is_some_and(|v| op.matches(v))
    }
    fn pseudo_class_matches(&self, _: PseudoClass<'_>) -> bool {
        false
    }
}

pub(super) struct Cascade<'a> {
    sheet: StyleSheet<'a>,
    nodes: Vec<Node<'a>>,
    budget: Cell<usize>,
}

impl<'a> Cascade<'a> {
    pub fn new(css: &'a str) -> Self {
        Self {
            sheet: StyleSheet::parse(css),
            nodes: Vec::new(),
            budget: Cell::new(250_000),
        }
    }

    pub fn current(&self) -> Style {
        self.nodes.last().map(|n| n.style).unwrap_or_default()
    }

    pub fn open(&mut self, name: &'a str, attrs: &'a [(String, String)]) -> Style {
        let mut style = Style {
            paints_background: false,
            width: None,
            padding: [0; 4],
            margin: if name == "p" { [12, 0, 12, 0] } else { [0; 4] },
            block: false,
            inline_flex: false,
            max_height: None,
            table_align: if name == "table" {
                self.current().align
            } else {
                None
            },
            inline_block: name == "div"
                && self
                    .nodes
                    .last()
                    .is_some_and(|parent| parent.name == "a" && parent.style.inline_block),
            shrink_wrap: name == "table"
                && attr(attrs, "align") == Some("center")
                && attr(attrs, "width").is_none(),
            spans_rows: attr(attrs, "rowspan")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|n| n > 1),
            top: attr(attrs, "valign") == Some("top"),
            float_right: false,
            height: None,
            border: None,
            radius: 0,
            ..self.current()
        };
        // Unstyled links use the reader's link colour. Explicit author rules
        // (including color:inherit) still take precedence.
        let link = name == "a" && attr(attrs, "href").is_some();
        let inherited_color = style.color;
        if link {
            style.color = None;
        }
        // A nested table establishes its own alignment context.
        if name == "table" {
            style.align = None;
            if attr(attrs, "align").is_some() {
                style.table_align = None;
            }
        }
        for (attr_name, property) in [
            ("color", "color"),
            ("bgcolor", "background"),
            ("align", "text-align"),
        ] {
            if let Some(value) = attr(attrs, attr_name) {
                style.apply(property, value);
            }
        }
        if matches!(name, "table" | "td" | "div" | "img")
            && let Some(width) = attr(attrs, "width")
        {
            style.apply(
                "width",
                &format!("{}px", width.trim().trim_end_matches("px")),
            );
        }
        if matches!(name, "img" | "td")
            && let Some(height) = attr(attrs, "height")
        {
            style.apply(
                "height",
                &format!("{}px", height.trim().trim_end_matches("px")),
            );
        }
        self.nodes.push(Node { name, attrs, style });
        let path = Path {
            nodes: &self.nodes,
            budget: &self.budget,
        };
        let mut set_property = |name: &str, value: &str| {
            if link && name == "color" && value.trim() == "inherit" {
                style.color = inherited_color;
            } else {
                style.apply(name, value);
            }
        };
        let mut important = Vec::new();
        let mut apply = |d: &simplecss::Declaration<'a>| {
            if d.important {
                important.push((d.name, d.value));
            } else {
                set_property(d.name, d.value);
            }
        };
        // Bound descendant matching work on untrusted, deeply nested mail.
        for rule in &self.sheet.rules {
            if self.budget.get() == 0 || self.nodes.len() > 64 {
                break;
            }
            self.budget.set(self.budget.get() - 1);
            if rule.selector.matches(&path) {
                for d in &rule.declarations {
                    apply(d);
                }
            }
        }
        if let Some(inline) = attr(attrs, "style") {
            for d in declarations(inline).flat_map(DeclarationTokenizer::from) {
                apply(&d);
            }
        }
        for (key, value) in important {
            set_property(key, value);
        }
        if name == "div"
            && style.paints_background
            && style.width.is_some()
            && self
                .nodes
                .iter()
                .rev()
                .nth(1)
                .is_some_and(|parent| parent.name == "a")
        {
            style.inline_block = true;
        }
        if name == "img"
            && let Some(max) = style.max_height
        {
            style.height = Some(style.height.map_or(max, |h| h.min(max)));
        }
        if let Some(node) = self.nodes.last_mut() {
            node.style = style;
        }
        style
    }

    pub fn close(&mut self, name: &str) {
        if let Some(index) = self.nodes.iter().rposition(|node| node.name == name) {
            self.nodes.truncate(index);
        }
    }
}

/// Ignore empty or malformed declarations without losing the rest of the
/// attribute. Quoted strings and URL arguments can contain semicolons.
pub(super) fn declarations(style: &str) -> impl Iterator<Item = &str> {
    let mut quote = None;
    let mut depth = 0usize;
    let mut escape = false;
    style
        .split(move |c: char| {
            if escape {
                escape = false;
                return false;
            }
            if c == '\\' {
                escape = true;
                return false;
            }
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else {
                match c {
                    '\'' | '"' => quote = Some(c),
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    ';' if depth == 0 => return true,
                    _ => {}
                }
            }
            false
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Collect embedded rules without loading linked resources.
pub(super) fn embedded(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut result = String::new();
    let mut offset = 0;
    while let Some(start) = lower[offset..].find("<style") {
        let start = offset + start + 6;
        let Some(open) = lower[start..].find('>') else {
            break;
        };
        let body = start + open + 1;
        let Some(end) = lower[body..].find("</style>") else {
            break;
        };
        if result.len() + end > 65536 {
            break;
        }
        result.push_str(&html[body..body + end]);
        result.push('\n');
        offset = body + end + 8;
    }
    result
}

/// Select the simple screen-width queries used by responsive mail templates.
/// Unknown media types and compound conditions stay inactive.
pub(super) fn screen_rules(css: &str, width: u16) -> String {
    let lower = css.to_ascii_lowercase();
    let mut out = String::new();
    let mut offset = 0;
    while let Some(start) = lower[offset..].find("@media") {
        let start = offset + start;
        out.push_str(&css[offset..start]);
        let Some((query, body)) = lower[start + 6..].split_once('{') else {
            return out;
        };
        let open = lower.len() - body.len();
        let mut depth = 1;
        let Some(end) = body.bytes().position(|b| {
            match b {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            depth == 0
        }) else {
            return out;
        };
        let query = query.trim();
        let condition = query
            .strip_prefix("only screen and")
            .or_else(|| query.strip_prefix("screen and"))
            .unwrap_or(query)
            .trim();
        if let Some((key, value)) = condition
            .strip_prefix('(')
            .and_then(|v| v.strip_suffix(')'))
            .and_then(|v| v.split_once(':'))
            && let Some(bound) = value
                .trim()
                .strip_suffix("px")
                .and_then(|v| v.parse::<u16>().ok())
            && match key.trim() {
                "max-width" => width <= bound,
                "min-width" => width >= bound,
                _ => false,
            }
        {
            out.push_str(&css[open..open + end]);
        }
        offset = open + end + 1;
    }
    out.push_str(&css[offset..]);
    out
}
