//! The model writes Markdown (**bold**, *italic*, `code`, # headings, - bullets). Telegram shows that raw
//! unless it is told how to read it, so replies go out as Telegram HTML: everything escaped, then only a
//! handful of tags. Anything unmatched (a lone `*`, snake_case, 2*3) stays as plain text.
//! On top of that, every message gets ZeroBrain's look, in line with the MRA site (calm, exact, no decoration):
//! the first line is the point, in bold with room under it; no emoji at the start of a line; "• Label: value"
//! lines get a bold label; rule lines go and empty lines never pile up. Buttons are words (`button_label`).
//! `plain` is the fallback when Telegram still rejects the formatting: the same text with the marks removed.
//! The cloud does the same in edge/src/style.ts; keep the two in step.

/// The style the models are asked to write in (the same words as STYLE_RULE in edge/src/style.ts).
pub const STYLE_RULE: &str = "Write like MRA Real Estate's website: calm, exact, confident. Open with the answer in one short sentence. Then at most two short paragraphs, or a short list where each line starts with a bold label and a colon, like - **Stamp duty:** 1.5%. Bold only labels and the one figure that matters. No emoji, no headings, no exclamation marks, no filler.";

/// Markdown (as models write it) to Telegram HTML, in ZeroBrain's look.
pub fn to_html(md: &str) -> String {
    let lines = tidy(md);
    let lead = bold_lead(&lines);
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 1);
    let mut in_code = false;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") {
            out.push(if in_code { "</pre>".into() } else { "<pre>".into() });
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push(escape(line));
            continue;
        }
        if i == 0 && lead {
            out.push(format!("<b>{}</b>", inline(t, true)));
            if lines.get(1).is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            continue;
        }
        out.push(block(line, true));
    }
    if in_code {
        out.push("</pre>".into());
    }
    out.join("\n").replace("<pre>\n", "<pre>").replace("\n</pre>", "</pre>")
}

/// The same text with the Markdown marks removed (no tags), for when HTML is refused.
pub fn plain(md: &str) -> String {
    let lines = tidy(md);
    let mut out: Vec<String> = lines.iter().filter(|l| !l.trim_start().starts_with("```")).map(|l| block(l, false)).collect();
    if bold_lead(&lines) && lines.get(1).is_some_and(|l| !l.trim().is_empty()) {
        out.insert(1, String::new());
    }
    out.join("\n")
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF | 0x21A9..=0x21AA | 0x25AA | 0x25AB | 0x25B6 | 0x25C0 | 0x25FB..=0x25FE | 0x203C | 0x2049 | 0x3030 | 0x303D)
}
fn is_emoji_mod(c: char) -> bool {
    matches!(c as u32, 0xFE0F | 0x20E3 | 0x200D | 0x1F3FB..=0x1F3FF)
}

/// A line without the emoji that start it.
pub fn strip_lead_emoji(line: &str) -> String {
    let t = line.trim_start();
    let indent = &line[..line.len() - t.len()];
    let mut rest = t;
    loop {
        let mut chars = rest.char_indices();
        match chars.next() {
            Some((_, c)) if is_emoji(c) => {
                let mut end = c.len_utf8();
                for (k, ch) in chars {
                    if is_emoji_mod(ch) || (is_emoji(ch) && rest[..k].ends_with('\u{200D}')) {
                        end = k + ch.len_utf8();
                    } else {
                        break;
                    }
                }
                rest = rest[end..].trim_start();
            }
            _ => break,
        }
    }
    if rest.len() == t.len() { line.to_string() } else { format!("{indent}{rest}") }
}

fn is_rule_line(l: &str) -> bool {
    let t: String = l.chars().filter(|c| !c.is_whitespace()).collect();
    t.chars().count() >= 3 && t.chars().all(|c| matches!(c, '-' | '_' | '=' | '—' | '–'))
}

/// The lines tidied: no lead emoji, no rule lines, at most one empty line in a row, no empty ends.
fn tidy(md: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    for raw in md.replace("\r\n", "\n").split('\n') {
        let fence = raw.trim_start().starts_with("```");
        if fence {
            in_code = !in_code;
        }
        let line = if in_code || fence { raw.to_string() } else { strip_lead_emoji(raw).trim_end().to_string() };
        if !in_code && !fence && is_rule_line(&line) {
            continue;
        }
        if line.trim().is_empty() && out.last().is_none_or(|l: &String| l.trim().is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out
}

fn bold_lead(lines: &[String]) -> bool {
    if lines.len() < 2 {
        return false;
    }
    let f = lines[0].trim();
    let numbered = f.split_once(['.', ')']).is_some_and(|(n, r)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()) && r.starts_with(' '));
    !f.is_empty() && f.chars().count() <= 160 && !f.starts_with(['-', '*', '+', '•', '·', '#', '/', '`']) && !numbered && !f.contains("**") && !f.contains("__")
}

/// "Label: value" where the label is a short name (1 to 5 words, no sentence inside).
fn split_label(s: &str) -> Option<(&str, &str)> {
    let (label, value) = s.split_once(": ")?;
    let label = label.trim();
    let value = value.trim_start();
    let bad = label.is_empty()
        || label.chars().count() > 40
        || value.is_empty()
        || label.contains(['*', '_', '`', ',', '.', '!', '?', ';', ':'])
        || label.split_whitespace().count() > 5
        || label.eq_ignore_ascii_case("http")
        || label.eq_ignore_ascii_case("https")
        || label.chars().all(|c| c.is_ascii_digit());
    (!bad).then_some((label, value))
}

// A button whose emoji was its verb keeps the verb as a word ("🗑 #12" -> "Delete #12").
fn icon_word(c: char) -> Option<&'static str> {
    Some(match c {
        '🗑' => "Delete",
        '❌' => "Remove",
        '▶' => "Start",
        '⏸' => "Pause",
        '⏹' => "Stop",
        '✅' => "Done",
        '➕' => "Add",
        '🔁' => "Retry",
        '↩' => "Undo",
        '✏' => "Edit",
        '🔒' => "Close",
        '🔓' => "Reopen",
        _ => return None,
    })
}

/// The symbols a button may carry, one meaning each (the same list as BUTTON_SYMBOLS in edge/src/style.ts).
pub const BUTTON_SYMBOLS: &[&str] = &["📅", "⏰", "🔎", "🏠", "🛠", "💻", "👍", "👎", "☰", "🗓", "🌅", "☀", "🔔", "🧠", "✅", "📸", "🗂", "🧑‍💼", "🤖", "📍", "🗺", "🧊", "🎬", "⚙", "🧾", "🏦", "📈", "📏", "📐", "💼", "📑", "✍", "🚗", "⚖", "📜", "📣", "🎙", "✏"];

/// A button label in ZeroBrain's style: plain words, led by one symbol from BUTTON_SYMBOLS when it has one.
pub fn button_label(s: &str) -> String {
    let t = s.trim();
    let thumbs = |x: &str| x == "👍" || x == "👎";
    if thumbs(t) || t.strip_prefix('✓').is_some_and(|r| thumbs(r.trim())) {
        return t.to_string();
    }
    if let Some(r) = t.strip_prefix('✅') {
        let r = r.trim_start_matches('\u{FE0F}').trim();
        if thumbs(r) {
            return format!("✓ {r}");
        }
    }
    let rest = strip_lead_emoji(t);
    let rest = rest.trim();
    if rest.len() == t.len() {
        return t.to_string();
    }
    let sym: String = t[..t.len() - strip_lead_emoji(t).trim_start().len()].trim().replace('\u{FE0F}', "");
    if !rest.is_empty() && BUTTON_SYMBOLS.contains(&sym.as_str()) {
        return t.to_string();
    }
    let word = t.chars().next().and_then(icon_word);
    match word {
        Some(w) if rest.is_empty() => w.to_string(),
        Some(w) if !rest.chars().next().is_some_and(|c| c.is_uppercase()) => format!("{w} {rest}"),
        _ if rest.is_empty() => t.to_string(),
        _ => rest.to_string(),
    }
}

/// The same reply markup with every inline button label in ZeroBrain's style.
pub fn look_markup(m: &serde_json::Value) -> serde_json::Value {
    let mut m = m.clone();
    if let Some(rows) = m.get_mut("inline_keyboard").and_then(|r| r.as_array_mut()) {
        // Telegram refuses the whole message when one button's callback data is over 64 bytes: drop that button
        for row in rows.iter_mut() {
            if let Some(btns) = row.as_array_mut() {
                btns.retain(|b| b.get("callback_data").and_then(|d| d.as_str()).map_or(true, |d| d.len() <= 64));
            }
        }
        rows.retain(|r| r.as_array().is_some_and(|b| !b.is_empty()));
        for row in rows.iter_mut() {
            if let Some(btns) = row.as_array_mut() {
                for b in btns.iter_mut() {
                    if let Some(t) = b.get("text").and_then(|t| t.as_str()).map(button_label) {
                        b["text"] = serde_json::Value::String(t);
                    }
                }
            }
        }
    }
    m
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
    // bullets ("* ", "- ", "+ ", "• ", "· ") -> "• ", numbered "1. " kept; a short "Label:" gets weight
    let mut item: Option<(String, &str)> = None;
    for b in ["* ", "- ", "+ ", "• ", "· "] {
        if let Some(rest) = t.strip_prefix(b) {
            item = Some(("•".to_string(), rest.trim_start()));
        }
    }
    if item.is_none() {
        if let Some((n, r)) = t.split_once(['.', ')']) {
            if !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()) && r.starts_with(' ') {
                item = Some((t[..n.len() + 1].to_string(), r.trim_start()));
            }
        }
    }
    if let Some((mark, rest)) = item {
        if !rest.starts_with("**") && !rest.starts_with("__") {
            if let Some((l, v)) = split_label(rest) {
                return if html {
                    format!("{indent}{mark} <b>{}:</b> {}", inline(l, true), inline(v, true))
                } else {
                    format!("{indent}{mark} {}: {}", inline(l, false), inline(v, false))
                };
            }
        }
        return format!("{indent}{mark} {}", inline(rest, html));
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
        assert_eq!(to_html("```\n**x** <y>\n```"), "<pre>**x** &lt;y&gt;</pre>");
        assert_eq!(to_html("```\nopen"), "<pre>open</pre>");
    }

    #[test]
    fn plain_fallback_drops_the_marks() {
        assert_eq!(plain("- **Stamp duty:** 1% *(Verified)*\n## Fees"), "• Stamp duty: 1% (Verified)\nFees");
        assert_eq!(plain("```\ncode\n```"), "code");
    }

    #[test]
    fn zerobrain_look_lead_labels_emoji() {
        let t = "🏦 ৳66,060 a month for 20 years.\n• Down payment: ৳16 lakh\n• Total paid: ৳1.59 crore\n\n_Banks add fees._";
        assert_eq!(to_html(t), "<b>৳66,060 a month for 20 years.</b>\n\n• <b>Down payment:</b> ৳16 lakh\n• <b>Total paid:</b> ৳1.59 crore\n\n<i>Banks add fees.</i>");
        assert_eq!(plain(t), "৳66,060 a month for 20 years.\n\n• Down payment: ৳16 lakh\n• Total paid: ৳1.59 crore\n\nBanks add fees.");
        assert_eq!(strip_lead_emoji("☁️ answer"), "answer");
        assert_eq!(strip_lead_emoji("🧑‍💼 Hiring"), "Hiring");
        assert_eq!(to_html("one line with 👍 inside"), "one line with 👍 inside");
        assert_eq!(to_html("Title\n———\n\n\n\nbody"), "<b>Title</b>\n\nbody");
        assert_eq!(to_html("• I met Rahim, and he said: wait"), "• I met Rahim, and he said: wait");
        assert_eq!(to_html("2. Stamp duty: 1.5%"), "2. <b>Stamp duty:</b> 1.5%");
    }

    #[test]
    fn buttons_are_words() {
        assert_eq!(button_label("🏠 Property tools"), "🏠 Property tools");
        assert_eq!(button_label("⏰ Remind"), "⏰ Remind");
        assert_eq!(button_label("🎉 Hired"), "Hired");
        assert_eq!(button_label("🗑 #12"), "Delete #12");
        assert_eq!(button_label("⏸ khatian"), "Pause khatian");
        assert_eq!(button_label("▶️ Learn now"), "Learn now");
        assert_eq!(button_label("👍"), "👍");
        assert_eq!(button_label("✅ 👎"), "✓ 👎");
        assert_eq!(button_label("+1 hour"), "+1 hour");
        let m = look_markup(&serde_json::json!({"inline_keyboard": [[{"text": "📄 Full notes", "callback_data": "x"}]]}));
        assert_eq!(m["inline_keyboard"][0][0]["text"], "Full notes");
    }

    #[test]
    fn the_answer_from_the_live_bot_renders() {
        let a = "When you register a flat, the government takes:\n\n- **Stamp duty:** 1% *(Verified)*\n- **VAT on developer flats:** 1% / 2% / 3% by flat size *(Size thresholds to confirm from SRO)*\n\nRates can change. Verify before you pay.";
        let h = to_html(a);
        assert!(!h.contains("**"));
        assert!(h.contains("• <b>VAT on developer flats:</b> 1% / 2% / 3% by flat size <i>(Size thresholds to confirm from SRO)</i>"));
    }
}
