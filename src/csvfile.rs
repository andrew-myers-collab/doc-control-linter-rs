//! Minimal CSV reader and writer (comma, double quote), close to the Python `csv` defaults.

/// Split CSV text into records. A blank line gives an empty record.
pub fn parse(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut at_start = true;
    let mut has_content = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_start => {
                in_quotes = true;
                at_start = false;
                has_content = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                at_start = true;
                has_content = true;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if has_content {
                    row.push(std::mem::take(&mut field));
                }
                rows.push(std::mem::take(&mut row));
                at_start = true;
                has_content = false;
            }
            _ => {
                field.push(c);
                at_start = false;
                has_content = true;
            }
        }
    }
    if in_quotes || has_content {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Quote a field only when it holds a comma, a quote, or a line break.
pub fn quote_field(f: &str) -> String {
    if f.contains(',') || f.contains('"') || f.contains('\n') || f.contains('\r') {
        format!("\"{}\"", f.replace('"', "\"\""))
    } else {
        f.to_string()
    }
}

/// One CSV line with a LF line end.
pub fn write_row(fields: &[String]) -> String {
    let parts: Vec<String> = fields.iter().map(|f| quote_field(f)).collect();
    let mut line = parts.join(",");
    line.push('\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_handles_quotes_and_blank_lines() {
        let rows = parse("a,b,c\r\n\"x, y\",\"say \"\"hi\"\"\",\n\nlast,\"multi\nline\",z");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], vec!["a", "b", "c"]);
        assert_eq!(rows[1], vec!["x, y", "say \"hi\"", ""]);
        assert!(rows[2].is_empty());
        assert_eq!(rows[3], vec!["last", "multi\nline", "z"]);
    }

    #[test]
    fn write_row_quotes_minimal() {
        let row = vec!["A".to_string(), "b,c".to_string(), "q\"x".to_string(), "Ops | Lead".to_string()];
        assert_eq!(write_row(&row), "A,\"b,c\",\"q\"\"x\",Ops | Lead\n");
    }
}
