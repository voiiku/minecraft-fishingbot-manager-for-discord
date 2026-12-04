//! Report rendering and command-result reply text.

/// General report; rendering omits empty lists and unset fields.
#[derive(Debug)]
pub struct Report {
    max_utf16_units: usize,
    /// Title; `None` omits the title and separator.
    pub title: Option<String>,
    /// Summary lines and list lines.
    pub basics: Vec<String>,
    /// Completed-operation details, whose status may remain unverified.
    pub succeeded: Vec<String>,
    /// Skipped-operation details.
    pub skipped: Vec<String>,
    /// Queued-operation details.
    pub queued: Vec<String>,
    /// Failed or incomplete-operation details.
    pub failed: Vec<String>,
    /// Verbatim content.
    pub content: Option<String>,
}

impl Report {
    /// Creates an empty report.
    pub fn new(max_utf16_units: usize) -> Self {
        Self {
            max_utf16_units,
            title: None,
            basics: Vec::new(),
            succeeded: Vec::new(),
            skipped: Vec::new(),
            queued: Vec::new(),
            failed: Vec::new(),
            content: None,
        }
    }

    /// Sets the report title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }
}

impl Report {
    /// Replaces summary information with count lines in the given order.
    pub fn set_counts(&mut self, counts: &[(&str, usize)]) {
        self.basics = counts
            .iter()
            .map(|(label, count)| crate::text!("count_line", label, count))
            .collect();
    }

    /// Renders the title, summary, detail sections, and verbatim content in order.
    /// Truncates by line beyond the UTF-16 target and reports the omitted-line count.
    /// The omission note is still rendered for very small targets, so it may exceed the limit.
    pub fn render(&self) -> String {
        let mut blocks: Vec<String> = Vec::new();

        let mut header: Vec<String> = Vec::new();
        if let Some(title) = &self.title {
            header.push(format!("{title}:"));
            header.push("=======================".to_string());
        }
        header.extend(self.basics.iter().map(|line| format!("- {line}")));
        if !header.is_empty() {
            blocks.push(header.join("\n"));
        }

        if !self.succeeded.is_empty() {
            Self::push_list_block(
                &mut blocks,
                crate::text!("report_succeeded_label"),
                &self.succeeded,
            );
        }
        if !self.skipped.is_empty() {
            Self::push_list_block(
                &mut blocks,
                crate::text!("report_skipped_label"),
                &self.skipped,
            );
        }
        if !self.queued.is_empty() {
            Self::push_list_block(
                &mut blocks,
                crate::text!("report_queued_label"),
                &self.queued,
            );
        }
        if !self.failed.is_empty() {
            Self::push_list_block(
                &mut blocks,
                crate::text!("report_failed_label"),
                &self.failed,
            );
        }
        if let Some(content) = &self.content {
            blocks.push(crate::text!("report_content", content));
        }

        let reply_text = blocks.join("\n\n");

        let max_utf16_units = self.max_utf16_units;
        if reply_text.utf16_len() <= max_utf16_units {
            return reply_text;
        }

        let lines: Vec<&str> = reply_text.lines().collect();
        let mut kept_lines: Vec<&str> = Vec::new();
        let mut used_chars = 0usize;
        for line in &lines {
            let line_chars = line.utf16_len() + 1;
            let omitted_line_count = lines.len() - kept_lines.len() - 1;
            let omitted_note = crate::text!("report_omitted_lines_note", omitted_line_count);
            if used_chars + line_chars + omitted_note.utf16_len() > max_utf16_units {
                break;
            }
            kept_lines.push(line);
            used_chars += line_chars;
        }

        // The omission note itself may exceed a very small limit.
        let dropped_line_count = lines.len() - kept_lines.len();
        let omitted_note = crate::text!("report_omitted_lines_note", dropped_line_count);
        format!("{}\n{}", kept_lines.join("\n"), omitted_note)
    }

    /// Appends a nonempty detail section.
    fn push_list_block(blocks: &mut Vec<String>, label: &str, lines: &[String]) {
        let mut block = vec![format!("{label}:")];
        block.extend(lines.iter().map(|line| format!("- {line}")));
        blocks.push(block.join("\n"));
    }
}

/// Reply length is measured with `reply_text.utf16_len()`.
/// Discord's 2000-character limit uses UTF-16 units (emoji and non-BMP characters use two).
trait Utf16Len {
    fn utf16_len(&self) -> usize;
}

impl Utf16Len for str {
    fn utf16_len(&self) -> usize {
        self.encode_utf16().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Non-BMP characters occupy two UTF-16 code units.
    #[test]
    fn length_counts_utf16_units() {
        assert_eq!("abc".utf16_len(), 3);
        assert_eq!("é€".utf16_len(), 2);
        assert_eq!("🐟".utf16_len(), 2); // One code point, two UTF-16 code units.
    }
}
