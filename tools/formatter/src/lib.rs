use techscript_ast::Program;

pub trait Formatter {
    fn format(&self, program: &Program) -> String;
}

pub struct DocumentFormatter {
    indent_size: usize,
}

impl DocumentFormatter {
    pub fn new(indent_size: usize) -> Self {
        Self { indent_size }
    }

    /// Deterministically and idempotently formats TechScript source code:
    /// - Strips UTF-8 BOM and normalizes CRLF/CR to LF
    /// - Trims trailing whitespace on non-multiline-string lines
    /// - Normalizes indentation to multiples of `self.indent_size` spaces
    /// - Collapses consecutive blank lines to at most one blank line
    /// - Ensures a single trailing newline on non-empty files
    pub fn format_source(&self, source: &str) -> String {
        let stripped = source.strip_prefix('\u{FEFF}').unwrap_or(source);
        let normalized_nl = stripped.replace("\r\n", "\n").replace('\r', "\n");

        if normalized_nl.trim().is_empty() {
            return String::new();
        }

        let mut out_lines: Vec<String> = Vec::new();
        let mut indent_stack: Vec<usize> = vec![0];
        let mut blank_run = 0usize;
        let mut in_triple_quote = false;

        for raw_line in normalized_nl.split('\n') {
            if in_triple_quote {
                out_lines.push(raw_line.to_string());
                if raw_line.contains("\"\"\"") {
                    in_triple_quote = false;
                }
                blank_run = 0;
                continue;
            }

            let trimmed_end = raw_line.trim_end();
            if trimmed_end.is_empty() {
                if !out_lines.is_empty() && blank_run == 0 {
                    out_lines.push(String::new());
                }
                blank_run += 1;
                continue;
            }
            blank_run = 0;

            let mut raw_cols = 0usize;
            let mut byte_idx = 0usize;
            for ch in trimmed_end.chars() {
                match ch {
                    ' ' => {
                        raw_cols += 1;
                        byte_idx += 1;
                    }
                    '\t' => {
                        raw_cols += self.indent_size;
                        byte_idx += 1;
                    }
                    _ => break,
                }
            }
            let content = &trimmed_end[byte_idx..];

            let current_raw = *indent_stack.last().unwrap_or(&0);
            if raw_cols > current_raw {
                indent_stack.push(raw_cols);
            } else {
                while indent_stack.len() > 1 && raw_cols < *indent_stack.last().unwrap() {
                    indent_stack.pop();
                }
            }

            let level = indent_stack.len() - 1;
            let mut formatted_line =
                String::with_capacity(level * self.indent_size + content.len());
            for _ in 0..(level * self.indent_size) {
                formatted_line.push(' ');
            }
            formatted_line.push_str(content);
            out_lines.push(formatted_line);

            // Track multiline triple-quoted string toggles (odd number of """ on line)
            let tq_count = content.matches("\"\"\"").count();
            if tq_count % 2 == 1 {
                in_triple_quote = true;
            }
        }

        while out_lines.last().is_some_and(|l| l.is_empty()) {
            out_lines.pop();
        }

        let mut result = out_lines.join("\n");
        if !result.is_empty() {
            result.push('\n');
        }
        result
    }
}

impl Formatter for DocumentFormatter {
    fn format(&self, _program: &Program) -> String {
        String::new()
    }
}
