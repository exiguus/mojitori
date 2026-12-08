/* markdown.rs
 *
 * SPDX-FileCopyrightText: 2026 Haydn Trowell
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Converts a page's corrected paragraphs into export formats.

use crate::page::ParagraphKind;

/// Renders paragraphs as Markdown.
pub fn paragraphs_to_markdown(paragraphs: &[(ParagraphKind, String)]) -> String {
    paragraphs
        .iter()
        .map(|(kind, text)| (*kind, text.trim()))
        .filter(|(_, text)| !text.is_empty())
        .map(|(kind, text)| format_block(kind, text))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn format_block(kind: ParagraphKind, text: &str) -> String {
    match kind {
        ParagraphKind::DocTitle => format!("# {text}"),
        ParagraphKind::ParagraphTitle => paragraph_title_heading(text),
        ParagraphKind::Formula => format!("$${text}$$"),
        // Table text is oar_ocr's already-rendered HTML for the recognized
        // table structure. We don't offer free-text editing on it (see
        // ParagraphKind::is_editable), so it passes through unchanged.
        ParagraphKind::Table => text.to_string(),
        ParagraphKind::Image
        | ParagraphKind::Chart
        | ParagraphKind::HeaderImage
        | ParagraphKind::FooterImage
        | ParagraphKind::Seal => format!("![Figure]({text})"),
        ParagraphKind::List => text
            .lines()
            .map(|line| format!("- {}", line.trim()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => text.to_string(),
    }
}

/// Approximates oar_ocr's "auto-detect numbering (1.2.3 -> ###)" rule for
/// ParagraphTitle elements. Falls back to `##` for unnumbered titles.
fn paragraph_title_heading(text: &str) -> String {
    let level = leading_number_depth(text).unwrap_or(2).clamp(2, 6);
    format!("{} {text}", "#".repeat(level))
}

/// Counts the dot-separated numeric segments in the leading token of `text`,
/// e.g. `"1.2.3 Results"` -> `Some(3)`. Returns `None` if the leading token
/// isn't purely numeric segments (e.g. an unnumbered title).
fn leading_number_depth(text: &str) -> Option<usize> {
    let first_token = text.split_whitespace().next()?;
    let trimmed = first_token.trim_end_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('.').collect();
    let all_numeric = parts
        .iter()
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    all_numeric.then_some(parts.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_title_becomes_heading() {
        assert_eq!(
            paragraph_title_heading("1.2.3 Results"),
            "### 1.2.3 Results"
        );
    }

    #[test]
    fn unnumbered_title_defaults_to_h2() {
        assert_eq!(paragraph_title_heading("Conclusion"), "## Conclusion");
    }

    #[test]
    fn table_passes_through_unchanged() {
        assert_eq!(
            format_block(ParagraphKind::Table, "<table></table>"),
            "<table></table>"
        );
    }

    #[test]
    fn doc_title_and_formula_wrap_correctly() {
        assert_eq!(format_block(ParagraphKind::DocTitle, "Title"), "# Title");
        assert_eq!(format_block(ParagraphKind::Formula, "E=mc^2"), "$$E=mc^2$$");
    }

    #[test]
    fn markdown_joins_blocks_with_blank_lines() {
        let paragraphs = vec![
            (ParagraphKind::DocTitle, "Report".to_string()),
            (ParagraphKind::ParagraphTitle, "1 Intro".to_string()),
            (ParagraphKind::Text, "Some text.".to_string()),
        ];
        assert_eq!(
            paragraphs_to_markdown(&paragraphs),
            "# Report\n\n## 1 Intro\n\nSome text."
        );
    }
}
