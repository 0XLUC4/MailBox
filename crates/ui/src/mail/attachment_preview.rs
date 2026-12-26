//! What an attachment contains, shown above its name: the picture, the first lines of a text or
//! Word document, the top of the first page of a PDF (Windows only: rendered by the system).

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::Arc;

use gpui::component::ActiveTheme as _;
use gpui::prelude::FluentBuilder as _;
use gpui::*;
use mailbox_core::Attachment;

use crate::attachments::is_image;
use crate::components::{Icon, IconName};
use crate::theme::{RADIUS_LG, SPACE_2, TEXT_XS, Theme};

pub const WIDTH: Pixels = px(260.);
const HEIGHT: Pixels = px(132.);

/// Bytes read from a text file, and characters shown.
const TEXT_BYTES: u64 = 8 * 1024;
const TEXT_CHARS: usize = 1200;
/// Lines that fit in [`HEIGHT`].
const TEXT_LINES: usize = 12;
/// Larger documents are not parsed.
const MAX_DOCUMENT_BYTES: u64 = 20 * 1024 * 1024;

const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];
/// Text read as sentences: lines wrap.
const PROSE: [&str; 3] = ["txt", "md", "markdown"];
/// Text whose lines matter: fixed-width font, no wrapping.
const CODE: [&str; 40] = [
    "bat",
    "c",
    "cfg",
    "conf",
    "cpp",
    "cs",
    "css",
    "csv",
    "diff",
    "go",
    "h",
    "htm",
    "html",
    "ini",
    "java",
    "js",
    "json",
    "jsx",
    "kt",
    "log",
    "lua",
    "patch",
    "php",
    "properties",
    "ps1",
    "py",
    "rb",
    "rs",
    "scss",
    "sh",
    "sql",
    "srt",
    "swift",
    "toml",
    "ts",
    "tsv",
    "tsx",
    "xml",
    "yaml",
    "yml",
];

/// How a file is previewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Prose,
    Code,
    Word,
    #[cfg(windows)]
    Pdf,
}

impl Kind {
    /// From the extension, else the MIME type (often a generic one); `None` = no preview.
    pub fn of(attachment: &Attachment) -> Option<Self> {
        let extension = attachment
            .name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();
        let extension = extension.as_str();
        #[cfg(windows)]
        if extension == "pdf" || attachment.mime == "application/pdf" {
            return Some(Self::Pdf);
        }
        if is_image(attachment) || PICTURES.contains(&extension) {
            Some(Self::Picture)
        } else if extension == "docx" {
            Some(Self::Word)
        } else if CODE.contains(&extension) {
            Some(Self::Code)
        } else if PROSE.contains(&extension) || attachment.mime == "text/plain" {
            Some(Self::Prose)
        } else {
            None
        }
    }

    /// Whether the file goes through a document parser.
    pub fn is_document(self) -> bool {
        !matches!(self, Self::Picture | Self::Prose | Self::Code)
    }
}

pub enum Preview {
    Loading,
    /// Empty, damaged, protected or too large.
    Unavailable,
    Picture(PathBuf),
    Text {
        text: SharedString,
        code: bool,
    },
    /// A rendered page and its height / width.
    #[cfg(windows)]
    Page(Arc<Image>, f32),
}

/// Reads the preview of a stored file. Slow: call it in the background.
pub fn load(kind: Kind, path: PathBuf) -> Preview {
    let text = |text: Option<String>, code| match text.as_deref().and_then(excerpt) {
        Some(text) => Preview::Text {
            text: text.into(),
            code,
        },
        None => Preview::Unavailable,
    };
    match kind {
        Kind::Picture => Preview::Picture(path),
        Kind::Prose => text(read_text(&path), false),
        Kind::Code => text(read_text(&path), true),
        Kind::Word => text(open_document(&path).and_then(word_text), false),
        #[cfg(windows)]
        Kind::Pdf => open_document(&path)
            .and_then(|file| {
                pdf_page(file)
                    .inspect_err(|err| {
                        crate::log::error(format_args!("PDF preview failed: {err}"));
                    })
                    .ok()
            })
            .unwrap_or(Preview::Unavailable),
    }
}

/// Opens a document unless it is too large to parse.
fn open_document(path: &Path) -> Option<File> {
    let file = File::open(path).ok()?;
    (file.metadata().ok()?.len() <= MAX_DOCUMENT_BYTES).then_some(file)
}

/// The beginning of a text file; `None` for binary content.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(TEXT_BYTES).read_to_end(&mut bytes).ok()?;
    decode(&bytes)
}

/// UTF-8, UTF-16 with a byte order mark (Notepad's "Unicode"), else Latin-1.
fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks().0.iter().copied().map(unit).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => return Some(utf16(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => return Some(utf16(rest, u16::from_be_bytes)),
        _ if bytes.contains(&0) => return None,
        _ => {}
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    Some(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        // Only the last character is cut: the file was not read to its end.
        Err(err) if err.error_len().is_none() => {
            String::from_utf8_lossy(&bytes[..err.valid_up_to()]).into_owned()
        }
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    })
}

/// The first lines of `text`; `None` when there is nothing to read.
fn excerpt(text: &str) -> Option<String> {
    let lines: Vec<&str> = text
        .trim_start_matches(['\r', '\n'])
        .lines()
        .take(TEXT_LINES)
        .collect();
    let excerpt: String = lines
        .join("\n")
        .replace('\t', "    ")
        .chars()
        .take(TEXT_CHARS)
        .collect();
    (!excerpt.trim().is_empty()).then_some(excerpt)
}

/// The text of a .docx file (a zip holding `word/document.xml`), one line per paragraph.
fn word_text(file: impl Read + Seek) -> Option<String> {
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .ok()?
        // Announced sizes can lie: what is really read is limited.
        .take(MAX_DOCUMENT_BYTES)
        .read_to_string(&mut xml)
        .ok()?;
    let document = roxmltree::Document::parse(&xml).ok()?;
    let paragraphs = document
        .descendants()
        .filter(|node| node.tag_name().name() == "p")
        .map(|paragraph| {
            paragraph
                .descendants()
                .filter_map(|node| match node.tag_name().name() {
                    "t" => node.text(),
                    "tab" | "br" => Some(" "),
                    _ => None,
                })
                .collect::<String>()
        })
        .filter(|paragraph| !paragraph.trim().is_empty())
        .take(TEXT_LINES);
    Some(paragraphs.collect::<Vec<_>>().join("\n"))
}

/// The first page of a PDF, rendered by Windows at twice the preview width (sharp on dense
/// screens).
#[cfg(windows)]
fn pdf_page(mut file: File) -> Result<Preview, Box<dyn std::error::Error>> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let source = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&source)?;
    writer.WriteBytes(&bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;

    let page = PdfDocument::LoadFromStreamAsync(&source)?
        .join()?
        .GetPage(0)?;
    let size = page.Size()?;
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(f32::from(WIDTH) as u32 * 2)?;
    let rendered = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&rendered, &options)?
        .join()?;

    let length = u32::try_from(rendered.Size()?)?;
    let reader = DataReader::CreateDataReader(&rendered.GetInputStreamAt(0)?)?;
    reader.LoadAsync(length)?.join()?;
    let mut png = vec![0; length as usize];
    reader.ReadBytes(&mut png)?;
    Ok(Preview::Page(
        Arc::new(Image::from_bytes(ImageFormat::Png, png)),
        size.Height / size.Width.max(1.),
    ))
}

/// The preview as the top of an attachment card.
pub fn render(preview: &Preview, t: &Theme, cx: &App) -> Div {
    let area = div()
        .w_full()
        .h(HEIGHT)
        .overflow_hidden()
        .rounded_t(RADIUS_LG)
        .border_b_1()
        .border_color(t.border_subtle)
        .bg(t.background);
    match preview {
        Preview::Loading | Preview::Unavailable => area,
        Preview::Picture(path) => {
            let subtle = t.text_subtle;
            area.child(
                img(path.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded_t(RADIUS_LG)
                    .with_fallback(move || {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::ImageOff)
                                    .size(px(20.))
                                    .text_color(subtle),
                            )
                            .into_any_element()
                    }),
            )
        }
        Preview::Text { text, code } => area
            .p(SPACE_2)
            .text_size(TEXT_XS)
            .text_color(t.text_muted)
            .when(*code, |el| {
                el.font_family(cx.theme().mono_font_family.clone())
                    .whitespace_nowrap()
            })
            .child(text.clone()),
        // The top of the page: that is where a document says what it is.
        #[cfg(windows)]
        Preview::Page(page, ratio) => area.child(
            img(page.clone())
                .w(WIDTH)
                .h(WIDTH * *ratio)
                .rounded_t(RADIUS_LG),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use mailbox_core::Attachment;

    use super::{Kind, decode, excerpt, word_text};

    fn kind(name: &str, mime: &str) -> Option<Kind> {
        Kind::of(&Attachment {
            name: name.into(),
            mime: mime.into(),
            size: 1,
        })
    }

    #[test]
    fn recognises_previewable_files() {
        let generic = "application/octet-stream";
        assert_eq!(kind("photo.JPG", generic), Some(Kind::Picture));
        assert_eq!(kind("scan", "image/png"), Some(Kind::Picture));
        assert_eq!(kind("notes.txt", generic), Some(Kind::Prose));
        assert_eq!(kind("data.csv", "text/csv"), Some(Kind::Code));
        assert_eq!(kind("letter.docx", generic), Some(Kind::Word));
        assert_eq!(kind("setup.exe", generic), None);
        assert_eq!(kind("invite.ics", "text/calendar"), None);
        #[cfg(windows)]
        assert_eq!(kind("invoice.pdf", generic), Some(Kind::Pdf));
    }

    #[test]
    fn decodes_common_encodings() {
        assert_eq!(decode("déjà".as_bytes()).as_deref(), Some("déjà"));
        assert_eq!(decode(b"\xef\xbb\xbfok").as_deref(), Some("ok"));
        assert_eq!(decode(b"\xff\xfeo\0k\0").as_deref(), Some("ok"));
        assert_eq!(decode(b"d\xe9j\xe0 vu").as_deref(), Some("déjà vu"));
        // Cut in the middle of the last character.
        assert_eq!(decode(b"ok\xc3").as_deref(), Some("ok"));
        assert_eq!(decode(b"MZ\0\x01"), None);
    }

    #[test]
    fn keeps_the_first_lines() {
        let long = "\n\nfirst\n".to_owned() + &"line\n".repeat(50);
        let shown = excerpt(&long).unwrap();
        assert!(shown.starts_with("first\nline"));
        assert_eq!(shown.lines().count(), super::TEXT_LINES);
        assert_eq!(excerpt(" \n \n"), None);
    }

    #[test]
    fn reads_word_paragraphs() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(
            br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Hello </w:t></w:r><w:r>
                <w:t>world</w:t></w:r></w:p><w:p/><w:p><w:t>Second</w:t></w:p></w:body></w:document>"#,
        )
        .unwrap();
        let file = zip.finish().unwrap();
        assert_eq!(word_text(file).as_deref(), Some("Hello world\nSecond"));
        assert_eq!(word_text(Cursor::new(b"not a zip")), None);
    }

    /// The smallest useful PDF: one blank page, twice as tall as wide.
    #[cfg(windows)]
    #[test]
    fn renders_the_first_page_of_a_pdf() {
        use super::{Preview, load};

        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for object in [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 200]>>",
        ] {
            offsets.push(pdf.len());
            writeln!(pdf, "{} 0 obj{object}endobj", offsets.len()).unwrap();
        }
        let xref = pdf.len();
        writeln!(pdf, "xref\n0 4\n0000000000 65535 f ").unwrap();
        for offset in offsets {
            writeln!(pdf, "{offset:010} 00000 n ").unwrap();
        }
        write!(
            pdf,
            "trailer<</Size 4/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF"
        )
        .unwrap();

        let path = std::env::temp_dir().join(format!("mailbox-preview-{}.pdf", std::process::id()));
        std::fs::write(&path, &pdf).unwrap();
        let page = load(Kind::Pdf, path.clone());
        std::fs::write(&path, b"%PDF-1.4 damaged").unwrap();
        let damaged = load(Kind::Pdf, path.clone());
        std::fs::remove_file(&path).unwrap();
        let Preview::Page(_, ratio) = page else {
            panic!("no page rendered");
        };
        assert!((ratio - 2.).abs() < 0.01);
        assert!(matches!(damaged, Preview::Unavailable));
    }
}
