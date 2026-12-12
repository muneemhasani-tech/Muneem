//! The model writes Markdown (**bold**, *italic*, `code`, # headings, - bullets). Telegram shows that raw
//! unless it is told how to read it, so replies go out as Telegram HTML: everything escaped, then only a
//! handful of tags. Anything unmatched (a lone `*`, snake_case, 2*3) stays as plain text.
//! `plain` is the fallback when Telegram still rejects the formatting: the same text with the marks removed.

/// Markdown (as models write it) to Telegram HTML.
pub fn to_html(md: &str) -> String {
    let mut out = String::with_capacity(md.len() + 32);
    let mut in_code = false;
    for (i, line) in md.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let t = line.trim_start();
        if t.starts_with("```") {
            out.push_str(if in_code { "</pre>" } else { "<pre>" });
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&escape(line));
            continue;
        }
        out.push_str(&block(line, true));
    }
    if in_code {
        out.push_str("</pre>");
    }
    out
}

/// The same text with the Markdown marks removed (no tags), for when HTML is refused.
pub fn plain(md: &str) -> String {
    md.split('\n')
        .filter(|l| !l.trim_start().starts_with("```"))
        .map(|l| block(l, false))
        .collect::<Vec<_>>()
        .join("\n")
}

fn block(line: &str, html: bool) -> String {
    let t = line.trim_start();
    let indent = &line[..line.len() - t.len()];
    // headings -> bold line
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
        let body = inline(t[hashes..].trim(), html);
        return if html { format!("{indent}<b>{body}</b>") } else { format!("{indent}{body}") };
    }
    // "* item" / "- item" bullets -> "• item"
    for b in ["* ", "- ", "+ "] {
        if let Some(rest) = t.strip_prefix(b) {
            return format!("{indent}• {}", inline(rest, html));
        }
    }
    format!("{indent}{}", inline(t, html))
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Inline marks on one line. A mark counts only when it has a matching closer on the same line, hugs
/// non-space text on the inside, and (for single `*`/`_`) is not glued to a letter or digit outside.
fn inline(s: &str, html: bool) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let push = |out: &mut String, ch: char| {
        if html {
            out.push_str(&escape(&ch.to_string()))
        } else {
            out.push(ch)
        }
    };
    'outer: while i < c.len() {
        // `code`
        if c[i] == '`' {
            if let Some(j) = find(&c, i + 1, "`") {
                if j > i + 1 {
                    let body: String = c[i + 1..j].iter().collect();
                    if html {
                        out.push_str(&format!("<code>{}</code>", escape(&body)));
                    } else {
                        out.push_str(&body);
                    }
                    i = j + 1;
                    continue;
                }
            }
        }
        // **bold** / __bold__
        for m in ["**", "__"] {
            if starts(&c, i, m) && i + 2 < c.len() && !c[i + 2].is_whitespace() {
                if let Some(j) = find(&c, i + 2, m) {
                    if j > i + 2 && !c[j - 1].is_whitespace() {
                        let body: String = c[i + 2..j].iter().collect();
                        let inner = inline(&body, html);
                        out.push_str(&if html { format!("<b>{inner}</b>") } else { inner });
                        i = j + 2;
                        continue 'outer;
                    }
                }
            }
        }
        // *italic* / _italic_
        if (c[i] == '*' || c[i] == '_') && !(i + 1 < c.len() && c[i + 1] == c[i]) {
            let m = c[i];
            let outside_ok = i == 0 || !c[i - 1].is_alphanumeric();
            if outside_ok && i + 1 < c.len() && !c[i + 1].is_whitespace() {
                if let Some(j) = find(&c, i + 1, &m.to_string()) {
                    let after_ok = j + 1 >= c.len() || !c[j + 1].is_alphanumeric();
                    if j > i + 1 && !c[j - 1].is_whitespace() && after_ok {
                        let body: String = c[i + 1..j].iter().collect();
                        let inner = inline(&body, html);
                        out.push_str(&if html { format!("<i>{inner}</i>") } else { inner });
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        if starts(&c, i, "**") || starts(&c, i, "__") {
            // an unmatched double mark that the loop above did not consume
            push(&mut out, c[i]);
            push(&mut out, c[i + 1]);
            i += 2;
            continue;
        }
        push(&mut out, c[i]);
        i += 1;
    }
    out
}

fn starts(c: &[char], i: usize, m: &str) -> bool {
    let m: Vec<char> = m.chars().collect();
    i + m.len() <= c.len() && c[i..i + m.len()] == m[..]
}

fn find(c: &[char], from: usize, m: &str) -> Option<usize> {
    (from..c.len()).find(|&k| starts(c, k, m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_italic_code_headings_bullets() {
        assert_eq!(to_html("- **Stamp duty:** 1% *(Verified)*"), "• <b>Stamp duty:</b> 1% <i>(Verified)</i>");
        assert_eq!(to_html("## Fees"), "<b>Fees</b>");
        assert_eq!(to_html("use `a<b`"), "use <code>a&lt;b</code>");
        assert_eq!(to_html("* item"), "• item");
        assert_eq!(to_html("**bold with *italic* inside**"), "<b>bold with <i>italic</i> inside</b>");
    }

    #[test]
    fn things_that_are_not_marks_stay_text() {
        assert_eq!(to_html("2*3 = 6 and 4*5"), "2*3 = 6 and 4*5");
        assert_eq!(to_html("file_name_here"), "file_name_here");
        assert_eq!(to_html("a lone * star"), "a lone * star");
        assert_eq!(to_html("unclosed **bold"), "unclosed **bold");
        assert_eq!(to_html("x < y & z > w"), "x &lt; y &amp; z &gt; w");
        assert_eq!(to_html("<b>not a tag</b>"), "&lt;b&gt;not a tag&lt;/b&gt;");
    }

    #[test]
    fn code_blocks_are_kept_verbatim_and_closed() {
        assert_eq!(to_html("```\n**x** <y>\n```"), "<pre>\n**x** &lt;y&gt;\n</pre>");
        assert_eq!(to_html("```\nopen"), "<pre>\nopen</pre>");
    }

    #[test]
    fn plain_fallback_drops_the_marks() {
        assert_eq!(plain("- **Stamp duty:** 1% *(Verified)*\n## Fees"), "• Stamp duty: 1% (Verified)\nFees");
        assert_eq!(plain("```\ncode\n```"), "code");
    }

    #[test]
    fn the_answer_from_the_live_bot_renders() {
        let a = "When you register a flat, the government takes:\n\n- **Stamp duty:** 1% *(Verified)*\n- **VAT on developer flats:** 1% / 2% / 3% by flat size *(Size thresholds to confirm from SRO)*\n\nRates can change. Verify before you pay.";
        let h = to_html(a);
        assert!(!h.contains("**"));
        assert!(h.contains("• <b>VAT on developer flats:</b> 1% / 2% / 3% by flat size <i>(Size thresholds to confirm from SRO)</i>"));
    }
}
