// ============================================================================
// FILE SUMMARY: Format-specific document extractors producing locator-annotated
// segments for Text/Markdown/Code, PDF, DOCX, PPTX, XLSX/ODS/CSV, and HTML.
// CONNECTIONS:
//   - Called by: crates/extractor-worker/src/main.rs.
//   - Uses: crates/extractor-worker/src/{limits,protocol}.rs.
// ============================================================================

use crate::limits::{
    check_zip_bomb_limits, verify_handle_identity, MAX_OUTPUT_TEXT_BYTES, MAX_PDF_PAGES,
};
use crate::protocol::{ExtractRequest, ExtractedSegment};
use calamine::{open_workbook_auto, Data, Reader};
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use scraper::{Html, Selector};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub fn extract_file(req: &ExtractRequest) -> Result<Vec<ExtractedSegment>, String> {
    // extract_file(req) opens target path once, verifies handle identity, and routes to format parser
    // Called from: handle_request_line() in crates/extractor-worker/src/main.rs
    // Connects to: verify_handle_identity() in limits.rs and format parsers below
    let path = Path::new(&req.path);
    let mut file = File::open(path).map_err(|e| format!("Open failed: {e}"))?;
    verify_handle_identity(&file, req.expected_fs_identity.as_deref())?;

    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    match ext.as_str() {
        "pdf" => extract_pdf(&mut file),
        "docx" => extract_docx(file),
        "pptx" => extract_pptx(file),
        "xlsx" | "xls" | "ods" => extract_spreadsheet(path),
        "html" | "htm" => extract_html(&mut file),
        _ => extract_text_or_code(&mut file),
    }
}

fn extract_text_or_code(file: &mut File) -> Result<Vec<ExtractedSegment>, String> {
    // extract_text_or_code() reads UTF-8/decoded lines while tracking exact line numbers and Markdown headings
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: ExtractedSegment (location_type = "lines")
    let mut buf = Vec::new();
    file.take(MAX_OUTPUT_TEXT_BYTES as u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    let (decoded, _, _) = encoding_rs::UTF_8.decode(&buf);

    let mut segments = Vec::new();
    let mut current_heading = String::new();
    let mut block_lines = Vec::new();
    let mut block_start = 1_i64;

    for (idx, line) in decoded.lines().enumerate() {
        let line_no = (idx + 1) as i64;
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            if !block_lines.is_empty() {
                segments.push(ExtractedSegment {
                    location_type: "lines".to_string(),
                    line_start: Some(block_start),
                    line_end: Some(line_no - 1),
                    page_num: None,
                    section_title: current_heading.clone(),
                    text: block_lines.join("\n"),
                });
                block_lines.clear();
            }
            current_heading = trimmed.trim_start_matches('#').trim().to_string();
            block_start = line_no;
        }
        block_lines.push(line.to_string());
        if block_lines.len() >= 45 {
            segments.push(ExtractedSegment {
                location_type: "lines".to_string(),
                line_start: Some(block_start),
                line_end: Some(line_no),
                page_num: None,
                section_title: current_heading.clone(),
                text: block_lines.join("\n"),
            });
            block_lines.clear();
            block_start = line_no + 1;
        }
    }

    if !block_lines.is_empty() {
        let end_line = block_start + (block_lines.len() as i64) - 1;
        segments.push(ExtractedSegment {
            location_type: "lines".to_string(),
            line_start: Some(block_start),
            line_end: Some(end_line),
            page_num: None,
            section_title: current_heading,
            text: block_lines.join("\n"),
        });
    }

    Ok(segments)
}

fn extract_pdf(file: &mut File) -> Result<Vec<ExtractedSegment>, String> {
    // extract_pdf() extracts page-numbered text up to MAX_PDF_PAGES from an opened PDF file handle
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: lopdf::Document and ExtractedSegment (location_type = "page")
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let doc = lopdf::Document::load_mem(&bytes).map_err(|e| format!("PDF parse error: {e}"))?;
    let pages = doc.get_pages();

    let mut out = Vec::new();
    let mut total_bytes = 0_usize;
    for (page_num, _) in pages.into_iter().take(MAX_PDF_PAGES) {
        if let Ok(page_text) = doc.extract_text(&[page_num]) {
            let cleaned = page_text.trim().to_string();
            if !cleaned.is_empty() {
                total_bytes += cleaned.len();
                out.push(ExtractedSegment {
                    location_type: "page".to_string(),
                    line_start: None,
                    line_end: None,
                    page_num: Some(page_num as i64),
                    section_title: format!("Page {page_num}"),
                    text: cleaned,
                });
                if total_bytes >= MAX_OUTPUT_TEXT_BYTES {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn extract_docx(file: File) -> Result<Vec<ExtractedSegment>, String> {
    // extract_docx() safely unpacks word/document.xml with zip-bomb checks and extracts paragraph text
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: check_zip_bomb_limits() in limits.rs and quick_xml::Reader
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("DOCX zip error: {e}"))?;
    let count = archive.len();
    check_zip_bomb_limits(count, 0, 0, 0)?;

    let doc_xml = archive
        .by_name("word/document.xml")
        .map_err(|e| format!("Missing word/document.xml: {e}"))?;
    check_zip_bomb_limits(count, doc_xml.compressed_size(), doc_xml.size(), 0)?;

    let mut xml_str = String::new();
    doc_xml
        .take(MAX_OUTPUT_TEXT_BYTES as u64)
        .read_to_string(&mut xml_str)
        .map_err(|e| e.to_string())?;

    let text = extract_xml_tag_text(&xml_str, b"w:t", b"w:p");
    Ok(vec![ExtractedSegment {
        location_type: "section".to_string(),
        line_start: None,
        line_end: None,
        page_num: None,
        section_title: "Document Body".to_string(),
        text,
    }])
}

fn extract_pptx(file: File) -> Result<Vec<ExtractedSegment>, String> {
    // extract_pptx() safely reads ppt/slides/slideN.xml entries with zip-bomb caps and records slide numbers
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: check_zip_bomb_limits() in limits.rs and ExtractedSegment (location_type = "slide")
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("PPTX zip error: {e}"))?;
    let total_entries = archive.len();
    check_zip_bomb_limits(total_entries, 0, 0, 0)?;

    let mut cumulative = 0_u64;
    let mut segments = Vec::new();
    for i in 0..total_entries {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        check_zip_bomb_limits(total_entries, entry.compressed_size(), entry.size(), cumulative)?;
        cumulative += entry.size();

        let name = entry.name().to_string();
        if let Some(rest) = name.strip_prefix("ppt/slides/slide") {
            if let Some(num_str) = rest.strip_suffix(".xml") {
                if let Ok(slide_no) = num_str.parse::<i64>() {
                    let mut xml_str = String::new();
                    entry
                        .take(512 * 1024)
                        .read_to_string(&mut xml_str)
                        .map_err(|e| e.to_string())?;
                    let text = extract_xml_tag_text(&xml_str, b"a:t", b"a:p");
                    if !text.trim().is_empty() {
                        segments.push(ExtractedSegment {
                            location_type: "slide".to_string(),
                            line_start: None,
                            line_end: None,
                            page_num: Some(slide_no),
                            section_title: format!("Slide {slide_no}"),
                            text,
                        });
                    }
                }
            }
        }
    }
    segments.sort_by_key(|s| s.page_num.unwrap_or(0));
    Ok(segments)
}

fn extract_xml_tag_text(xml: &str, text_tag: &[u8], para_end_tag: &[u8]) -> String {
    // extract_xml_tag_text() extracts plain text inside XML tags with DTD/entity expansion ignored
    // Called from: extract_docx and extract_pptx in crates/extractor-worker/src/extractors.rs
    // Connects to: quick_xml::Reader streaming token loop
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut inside_target = false;
    let mut out = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref() == text_tag => inside_target = true,
            Ok(Event::End(e)) if e.name().as_ref() == text_tag => inside_target = false,
            Ok(Event::End(e)) if e.name().as_ref() == para_end_tag => out.push('\n'),
            Ok(Event::Text(t)) if inside_target => {
                if let Ok(unescaped) = t.unescape() {
                    out.push_str(&unescaped);
                }
                if out.len() >= MAX_OUTPUT_TEXT_BYTES {
                    break;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn extract_spreadsheet(path: &Path) -> Result<Vec<ExtractedSegment>, String> {
    // extract_spreadsheet() reads .xlsx/.xls/.ods sheets in 25-row header-prefixed batches (§6.5-D)
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: calamine::open_workbook_auto and ExtractedSegment (location_type = "sheet")
    let mut workbook = open_workbook_auto(path).map_err(|e| format!("Spreadsheet error: {e}"))?;
    let sheet_names = workbook.sheet_names().to_vec();
    let mut out = Vec::new();

    for sheet_name in sheet_names {
        if let Ok(range) = workbook.worksheet_range(&sheet_name) {
            let mut rows_iter = range.rows();
            let header = rows_iter
                .next()
                .map(format_cells)
                .unwrap_or_default();

            let mut batch = Vec::new();
            let mut start_row = 2_i64;
            for (offset, row) in rows_iter.enumerate() {
                let row_no = (offset + 2) as i64;
                let line = format_cells(row);
                if !line.trim().is_empty() {
                    batch.push(line);
                }
                if batch.len() >= 25 {
                    out.push(ExtractedSegment {
                        location_type: "sheet".to_string(),
                        line_start: Some(start_row),
                        line_end: Some(row_no),
                        page_num: None,
                        section_title: sheet_name.clone(),
                        text: format!("{header}\n{}", batch.join("\n")),
                    });
                    batch.clear();
                    start_row = row_no + 1;
                }
            }
            if !batch.is_empty() {
                let end_row = start_row + (batch.len() as i64) - 1;
                out.push(ExtractedSegment {
                    location_type: "sheet".to_string(),
                    line_start: Some(start_row),
                    line_end: Some(end_row),
                    page_num: None,
                    section_title: sheet_name,
                    text: format!("{header}\n{}", batch.join("\n")),
                });
            }
        }
    }
    Ok(out)
}

fn format_cells(cells: &[Data]) -> String {
    // format_cells() formats spreadsheet row cells as tab-separated text
    // Called from: extract_spreadsheet() in crates/extractor-worker/src/extractors.rs
    // Connects to: ExtractedSegment.text
    cells
        .iter()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join("\t")
}

fn extract_html(file: &mut File) -> Result<Vec<ExtractedSegment>, String> {
    // extract_html() strips scripts/styles and extracts visible readable text from local .html files
    // Called from: extract_file() in crates/extractor-worker/src/extractors.rs
    // Connects to: scraper::Html and ExtractedSegment (location_type = "section")
    let mut raw = String::new();
    file.take(MAX_OUTPUT_TEXT_BYTES as u64)
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    let doc = Html::parse_document(&raw);
    let body_sel = Selector::parse("p, h1, h2, h3, h4, li, td, pre").unwrap();
    let mut lines = Vec::new();
    for el in doc.select(&body_sel) {
        let t = el.text().collect::<Vec<_>>().join(" ");
        let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !trimmed.is_empty() {
            lines.push(trimmed);
        }
    }
    Ok(vec![ExtractedSegment {
        location_type: "section".to_string(),
        line_start: None,
        line_end: None,
        page_num: None,
        section_title: "HTML Document".to_string(),
        text: lines.join("\n"),
    }])
}
