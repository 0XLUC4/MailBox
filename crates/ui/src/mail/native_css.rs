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
    pub size: Option<u8>,
    pub line_height: Option<u8>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: Option<&'static str>,
    pub hidden: bool,
    pub padding: u8,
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
    value.strip_suffix("px")?.parse().ok()
}

impl Style {
    fn apply(&mut self, name: &str, value: &str) {
        let value = value.trim();
        match name {
            "font-weight" => {
                self.bold = matches!(value, "bold" | "bolder" | "600" | "700" | "800" | "900")
            }
            "font-style" => self.italic = matches!(value, "italic" | "oblique"),
            "text-decoration" => self.underline = value.contains("underline"),
            "font-family" => self.family = crate::theme::mail_font(value),
            "font-size" => {
                if let Some(size) = px(value) {
                    self.size = Some(size.clamp(10, 48));
                }
            }
            "line-height" => self.line_height = px(value).map(|h| h.min(80)),
            "color" => self.color = color(value).or(self.color),
            "background" | "background-color" => self.background = color(value).or(self.background),
            "padding" => {
                self.padding = value
                    .split_whitespace()
                    .next()
                    .and_then(px)
                    .unwrap_or(0)
                    .min(24)
            }
            "border-radius" => self.radius = px(value).unwrap_or(0).min(24),
            "text-align" => {
                self.align = match value {
                    "center" => Some("center"),
                    "right" => Some("right"),
                    _ => None,
                }
            }
            "display" => self.hidden = value == "none",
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
            padding: 0,
            radius: 0,
            ..self.current()
        };
        for (attr_name, property) in [
            ("color", "color"),
            ("bgcolor", "background"),
            ("align", "text-align"),
        ] {
            if let Some(value) = attr(attrs, attr_name) {
                style.apply(property, value);
            }
        }
        self.nodes.push(Node { name, attrs, style });
        let path = Path {
            nodes: &self.nodes,
            budget: &self.budget,
        };
        let mut important = Vec::new();
        let mut apply = |d: &simplecss::Declaration<'a>| {
            if d.important {
                important.push((d.name, d.value));
            } else {
                style.apply(d.name, d.value);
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
            for d in DeclarationTokenizer::from(inline) {
                apply(&d);
            }
        }
        for (key, value) in important {
            style.apply(key, value);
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
