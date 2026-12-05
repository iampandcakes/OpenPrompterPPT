// Reads a Word (.docx) or PDF file into paragraphs for the prompter.
//
// The paragraphs have the same shape as the PowerPoint bridge's notes
// (bullet, level and runs of text with bold / italic / underline /
// strikethrough), so the prompter shows them the same way. A paragraph can
// also be a divider: a thin line where the document has a page or section
// break. Dividers have no text, so older versions just show a blank line.
//
// Word: text, bold, italic, underline, strikethrough, bullets and numbered
// lists (as bullets), list levels and headings (in bold) are kept. Tables are
// read cell by cell. Text boxes, deleted tracked changes and fields' code are
// left out.
//
// PDF: only the text (a PDF does not say where its paragraphs are, so they
// are worked out from the lines). Each page after the first starts with a
// divider. Scanned PDFs (pictures of text) have no text to read.

use std::io::Read;
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub t: String,
    #[serde(skip_serializing_if = "is_false")]
    pub b: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub i: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub u: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub s: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub bullet: bool,
    pub level: u32,
    pub runs: Vec<Run>,
    /// Set on a divider (a page or section break). The text is a label, or empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub divider: Option<String>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl Paragraph {
    fn new() -> Self {
        Paragraph { bullet: false, level: 1, runs: Vec::new(), divider: None }
    }
    fn divider(label: &str) -> Self {
        Paragraph { divider: Some(label.to_string()), ..Paragraph::new() }
    }
    fn text(&self) -> String {
        self.runs.iter().map(|r| r.t.as_str()).collect()
    }
    fn is_empty(&self) -> bool {
        self.divider.is_none() && self.text().trim().is_empty()
    }
    /// Adds text, joining it to the last run if that has the same style.
    fn push(&mut self, run: Run) {
        if run.t.is_empty() {
            return;
        }
        if let Some(last) = self.runs.last_mut() {
            if (last.b, last.i, last.u, last.s) == (run.b, run.i, run.u, run.s) {
                last.t.push_str(&run.t);
                return;
            }
        }
        self.runs.push(run);
    }
}

pub struct Document {
    /// The file name, for showing in the top bar.
    pub name: String,
    pub paragraphs: Vec<Paragraph>,
}

impl Document {
    /// All the text, one paragraph per line.
    pub fn plain(&self) -> String {
        self.paragraphs
            .iter()
            .filter(|p| p.divider.is_none())
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Reads a .docx or .pdf file. The error is a message for the operator.
pub fn load(path: &Path) -> Result<Document, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let bytes = std::fs::read(path).map_err(|e| format!("Could not open {name}: {e}"))?;
    let paragraphs = match ext.as_str() {
        "docx" => paragraphs_from_docx(&bytes)?,
        "pdf" => paragraphs_from_pdf(&bytes)?,
        "doc" | "rtf" | "odt" => {
            return Err(format!(
                "{name} is an older or different format. In Word, use File > Save As > Word Document (.docx), then open that."
            ))
        }
        _ => return Err(format!("{name} is not a Word (.docx) or PDF file.")),
    };
    let paragraphs = tidy(paragraphs);
    if paragraphs.iter().all(|p| p.is_empty()) {
        return Err(if ext == "pdf" {
            format!("{name} has no text to read. It may be scanned pages (pictures of text).")
        } else {
            format!("{name} has no text in it.")
        });
    }
    Ok(Document { name, paragraphs })
}

/// Removes blank lines and dividers at the start and end, more than one blank
/// line in a row, and dividers next to each other.
fn tidy(list: Vec<Paragraph>) -> Vec<Paragraph> {
    let mut out: Vec<Paragraph> = Vec::new();
    for p in list {
        let last = out.last();
        if p.divider.is_some() {
            // No divider first, or straight after another (or a blank line).
            while out.last().map(|l| l.is_empty()).unwrap_or(false) {
                out.pop();
            }
            if out.is_empty() || out.last().map(|l| l.divider.is_some()).unwrap_or(false) {
                continue;
            }
        } else if p.is_empty() {
            let skip = match last {
                None => true,
                Some(l) => l.is_empty() || l.divider.is_some(),
            };
            if skip {
                continue;
            }
        }
        out.push(p);
    }
    while out.last().map(|l| l.is_empty() || l.divider.is_some()).unwrap_or(false) {
        out.pop();
    }
    out
}

// ---------------------------------------------------------------------
// Word
// ---------------------------------------------------------------------

fn paragraphs_from_docx(bytes: &[u8]) -> Result<Vec<Paragraph>, String> {
    let bad = || "This Word file could not be read. Try opening it in Word and saving it again.".to_string();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| bad())?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .map_err(|_| bad())?
        .read_to_string(&mut xml)
        .map_err(|_| bad())?;
    parse_document_xml(&xml).map_err(|_| bad())
}

/// "On" for Word's on / off settings such as <w:b/> or <w:b w:val="0"/>.
fn on(e: &BytesStart) -> bool {
    match attr(e, "val") {
        None => true,
        Some(v) => !matches!(v.as_str(), "0" | "false" | "off" | "none"),
    }
}

/// A w: attribute's value, by its name without the prefix.
#[allow(deprecated)] // unescape_value is the simplest call that does what is needed here
fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        if a.key.local_name().as_ref() == name {
            a.unescape_value().ok().map(|v| v.to_string())
        } else {
            None
        }
    })
}

fn parse_document_xml(xml: &str) -> Result<Vec<Paragraph>, quick_xml::Error> {
    let mut reader = Reader::from_str(xml);
    let mut out: Vec<Paragraph> = Vec::new();
    let mut para = Paragraph::new();
    let mut heading = false;
    let mut break_after = false; // a section break at the end of this paragraph
    let mut run = Run::default();
    let mut in_text = false;
    let mut in_ppr = false;
    // Inside parts that are left out (text boxes, the copy Word keeps for
    // older programs). Counts how deep, as they can nest.
    let mut skip = 0u32;

    let finish = |para: &mut Paragraph, heading: bool, out: &mut Vec<Paragraph>| {
        let mut done = std::mem::replace(para, Paragraph::new());
        if heading {
            for r in &mut done.runs {
                r.b = true;
            }
        }
        // The next line of the same paragraph keeps its list style.
        para.bullet = done.bullet;
        para.level = done.level;
        out.push(done);
    };

    loop {
        let event = reader.read_event()?;
        let (e, empty) = match &event {
            Event::Start(e) => (Some(e.clone()), false),
            Event::Empty(e) => (Some(e.clone()), true),
            _ => (None, false),
        };
        if let Some(e) = e {
            let local = e.local_name();
            let name = local.as_ref();
            if matches!(name, "txbxContent" | "Fallback") {
                if !empty {
                    skip += 1;
                }
                continue;
            }
            if skip > 0 {
                continue;
            }
            match name {
                "p" => {
                    para = Paragraph::new();
                    heading = false;
                    break_after = false;
                }
                "pPr" if !empty => in_ppr = true,
                "pStyle" => {
                    let style = attr(&e, "val").unwrap_or_default().to_lowercase();
                    if style.starts_with("heading") || style == "title" || style == "subtitle" {
                        heading = true;
                    }
                    if style.starts_with("list") {
                        para.bullet = true;
                    }
                }
                "numPr" => para.bullet = true,
                "ilvl" => {
                    let level: u32 = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    para.level = level.min(8) + 1;
                }
                "sectPr" if in_ppr => break_after = true,
                "r" => run = Run::default(),
                "b" if !in_ppr => run.b = on(&e),
                "i" if !in_ppr => run.i = on(&e),
                "u" if !in_ppr => run.u = on(&e),
                "strike" | "dstrike" if !in_ppr => run.s = on(&e),
                "t" if !empty => in_text = true,
                "tab" if !in_ppr => para.push(Run { t: " ".into(), ..run.clone() }),
                "br" | "cr" => {
                    let page = attr(&e, "type").map(|t| t == "page").unwrap_or(false);
                    finish(&mut para, heading, &mut out);
                    if page {
                        out.push(Paragraph::divider(""));
                    }
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::End(e) => {
                let local = e.local_name();
                let name = local.as_ref();
                if matches!(name, "txbxContent" | "Fallback") {
                    skip = skip.saturating_sub(1);
                    continue;
                }
                if skip > 0 {
                    continue;
                }
                match name {
                    "t" => in_text = false,
                    "pPr" => in_ppr = false,
                    "p" => {
                        finish(&mut para, heading, &mut out);
                        if break_after {
                            out.push(Paragraph::divider(""));
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) if in_text && skip == 0 => {
                para.push(Run { t: t.xml10_content().to_string(), ..run.clone() });
            }
            Event::GeneralRef(r) if in_text && skip == 0 => {
                let text = match r.resolve_char_ref()? {
                    Some(c) => c.to_string(),
                    None => match r.xml10_content().as_ref() {
                        "amp" => "&".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "quot" => "\"".into(),
                        "apos" => "'".into(),
                        _ => String::new(),
                    },
                };
                para.push(Run { t: text, ..run.clone() });
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------

fn paragraphs_from_pdf(bytes: &[u8]) -> Result<Vec<Paragraph>, String> {
    let bad = |detail: &str| format!("This PDF could not be read ({detail}). If it is password protected, save a copy without the password.");
    // The PDF reader can panic on unusual files; treat that as unreadable.
    let pages = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(bytes))
        .map_err(|_| bad("unusual file"))?
        .map_err(|e| bad(&e.to_string()))?;
    let mut out = Vec::new();
    for (n, page) in pages.iter().enumerate() {
        if n > 0 {
            out.push(Paragraph::divider(&format!("Page {}", n + 1)));
        }
        out.extend(paragraphs_from_lines(page));
    }
    Ok(out)
}

const BULLETS: [&str; 7] = ["•", "●", "▪", "◦", "-", "–", "*"];

/// Works out paragraphs from a page's lines of text. A blank line, a bullet,
/// or a short line ending a sentence ends a paragraph; other lines are joined
/// (a word split with a hyphen at the end of a line is put back together).
pub fn paragraphs_from_lines(text: &str) -> Vec<Paragraph> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim()).collect();
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out = Vec::new();
    let mut current: Option<(bool, String)> = None; // (bullet, text)
    let mut last_short = false; // the line before stopped well before the edge
    let flush = |current: &mut Option<(bool, String)>, out: &mut Vec<Paragraph>| {
        if let Some((bullet, text)) = current.take() {
            let mut p = Paragraph::new();
            p.bullet = bullet;
            p.push(Run { t: text, ..Run::default() });
            out.push(p);
        }
    };
    for line in lines {
        if line.is_empty() {
            flush(&mut current, &mut out);
            out.push(Paragraph::new());
            last_short = false;
            continue;
        }
        // A short line, then one starting with a capital: a new paragraph.
        let starts_upper = line.chars().next().map(|c| c.is_uppercase()).unwrap_or(false);
        if last_short && starts_upper {
            flush(&mut current, &mut out);
        }
        let bullet = BULLETS.iter().find_map(|b| {
            line.strip_prefix(b).filter(|rest| rest.starts_with(' ')).map(|rest| rest.trim_start())
        });
        if let Some(rest) = bullet {
            flush(&mut current, &mut out);
            current = Some((true, rest.to_string()));
        } else if let Some((_, text)) = current.as_mut() {
            let starts_lower = line.chars().next().map(|c| c.is_lowercase()).unwrap_or(false);
            if text.ends_with('-') && starts_lower {
                text.pop();
            } else {
                text.push(' ');
            }
            text.push_str(line);
        } else {
            current = Some((false, line.to_string()));
        }
        // A sentence ending well before the edge of the page ends the paragraph.
        let short = line.chars().count() * 10 < longest * 7;
        if short && line.ends_with(['.', '!', '?', ':']) {
            flush(&mut current, &mut out);
        }
        last_short = short && !line.ends_with('-');
    }
    flush(&mut current, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(list: &[Paragraph]) -> Vec<String> {
        list.iter()
            .map(|p| match &p.divider {
                Some(label) => format!("--{label}--"),
                None => p.text(),
            })
            .collect()
    }

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    #[test]
    fn reads_word_text_and_formatting() {
        let xml = format!(
            r#"<w:document {W}><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Welcome</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:rPr><w:b/><w:i/></w:rPr><w:t>everyone</w:t></w:r><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t> &amp; friends</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>A point</w:t></w:r></w:p>
            <w:p><w:r><w:t>Before</w:t></w:r><w:r><w:br w:type="page"/></w:r><w:r><w:t>After</w:t></w:r></w:p>
            <w:p><w:r><w:delText>gone</w:delText></w:r><w:r><w:t>Kept</w:t></w:r></w:p>
            </w:body></w:document>"#
        );
        let list = tidy(parse_document_xml(&xml).unwrap());
        assert_eq!(texts(&list), ["Welcome", "Hello everyone & friends", "A point", "Before", "----", "After", "Kept"]);
        assert!(list[0].runs[0].b, "heading is bold");
        assert_eq!(list[1].runs.len(), 3);
        assert!(list[1].runs[1].b && list[1].runs[1].i);
        assert!(!list[1].runs[2].b, "w:val=0 turns bold off");
        assert!(list[2].bullet);
        assert_eq!(list[2].level, 2);
    }

    #[test]
    fn leaves_out_text_boxes() {
        let xml = format!(
            r#"<w:document {W}><w:body><w:p><w:r><w:t>Main</w:t></w:r><w:r><w:txbxContent><w:p><w:r><w:t>Box</w:t></w:r></w:p></w:txbxContent></w:r></w:p></w:body></w:document>"#
        );
        assert_eq!(texts(&tidy(parse_document_xml(&xml).unwrap())), ["Main"]);
    }

    #[test]
    fn rebuilds_pdf_paragraphs() {
        let page = "Good evening and welcome to the annual\nmeeting of the society. It is good to\nsee you all.\n\n• First point\n• Second point that runs on to a\nsecond line\nA new para-\ngraph starts here and keeps going for a while.";
        let list = tidy(paragraphs_from_lines(page));
        assert_eq!(
            texts(&list),
            [
                "Good evening and welcome to the annual meeting of the society. It is good to see you all.",
                "",
                "First point",
                "Second point that runs on to a second line",
                "A new paragraph starts here and keeps going for a while."
            ]
        );
        assert!(list[2].bullet && list[3].bullet && !list[4].bullet);
    }

    /// Prints what a real file turns into. Run with:
    /// set OPPPT_DOC=C:\path\file.docx && cargo test --lib show_document -- --ignored --nocapture
    #[test]
    #[ignore]
    fn show_document() {
        let path = std::env::var("OPPPT_DOC").expect("set OPPPT_DOC to a .docx or .pdf");
        let doc = load(Path::new(&path)).unwrap();
        for p in &doc.paragraphs {
            let style: String = p
                .runs
                .iter()
                .map(|r| format!("{}{}{}{}", if r.b { "B" } else { "" }, if r.i { "I" } else { "" }, if r.u { "U" } else { "" }, if r.s { "S" } else { "" }))
                .collect::<Vec<_>>()
                .join(",");
            match &p.divider {
                Some(label) => println!("---- {label} ----"),
                None => println!("{}{}{} [{}]", "  ".repeat(p.level as usize - 1), if p.bullet { "• " } else { "" }, p.text(), style),
            }
        }
    }

    #[test]
    fn tidies_blank_lines_and_dividers() {
        let mut list = vec![Paragraph::divider(""), Paragraph::new()];
        let mut a = Paragraph::new();
        a.push(Run { t: "A".into(), ..Run::default() });
        list.push(a.clone());
        list.extend([Paragraph::new(), Paragraph::new(), Paragraph::divider(""), Paragraph::divider("x"), a, Paragraph::new(), Paragraph::divider("")]);
        assert_eq!(texts(&tidy(list)), ["A", "----", "A"]);
    }
}
