//! Deterministic, rule-based chunker. Every chunk is a contiguous slice of the source, so the chunks
//! concatenated in order reproduce the source byte for byte.
//! 1. split before every `## ` / `### ` header line (outside code fences);
//! 2. a section over `max` tokens is split after blank lines and the pieces are packed greedily;
//! 3. a paragraph still over `max` is split on sentence ends (then words, then characters as a last
//!    resort) and its chunks are tagged `split_part = (n, N)`, 1-based, sharing one `group`.

use super::tokens::TokenCount;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub heading: String,
    pub text: String,
    /// `(n, N)` for chunks of one hard-split paragraph.
    pub split_part: Option<(usize, usize)>,
    /// Index of the hard-split paragraph inside the document (same for all its parts).
    pub group: Option<usize>,
}

fn is_header(line: &str) -> bool {
    line.starts_with("## ") || line.starts_with("### ")
}

/// Sections as contiguous slices; the first may be a preamble without a header.
pub fn sections(md: &str) -> Vec<&str> {
    let mut starts = vec![0usize];
    let mut in_fence = false;
    let mut pos = 0usize;
    for line in md.split_inclusive('\n') {
        let t = line.trim_end_matches(['\n', '\r']);
        if t.trim_start().starts_with("```") {
            in_fence = !in_fence;
        } else if !in_fence && is_header(t) && pos != 0 {
            starts.push(pos);
        }
        pos += line.len();
    }
    starts.push(md.len());
    starts.windows(2).map(|w| &md[w[0]..w[1]]).filter(|s| !s.is_empty()).collect()
}

fn heading_of(section: &str) -> String {
    let first = section.lines().next().unwrap_or("");
    if is_header(first) {
        first.trim_start_matches('#').trim().to_string()
    } else {
        String::from("(preamble)")
    }
}

/// Split after each blank line (a line that is empty or only whitespace); separators stay with the piece before them.
fn paragraphs(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut pos, mut prev_blank) = (0usize, 0usize, false);
    for line in s.split_inclusive('\n') {
        let blank = line.trim().is_empty();
        if prev_blank && !blank && pos > start {
            out.push(&s[start..pos]);
            start = pos;
        }
        prev_blank = blank;
        pos += line.len();
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Pieces ending after `.`, `!` or `?` followed by whitespace (the whitespace stays with the sentence), or after a newline.
fn sentences(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        let end = if c == b'\n' {
            Some(i + 1)
        } else if matches!(c, b'.' | b'!' | b'?') && i + 1 < b.len() && (b[i + 1] == b' ' || b[i + 1] == b'\t') {
            let mut j = i + 1;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            Some(j)
        } else {
            None
        };
        if let Some(e) = end {
            out.push(&s[start..e]);
            start = e;
            i = e;
        } else {
            i += 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Pieces ending after a run of whitespace.
fn words(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut prev_ws = false;
    for (i, c) in s.char_indices() {
        let ws = c.is_whitespace();
        if prev_ws && !ws {
            out.push(&s[start..i]);
            start = i;
        }
        prev_ws = ws;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Longest char-boundary prefixes that fit `max`.
fn chars_fit<'a>(s: &'a str, tc: &dyn TokenCount, max: usize) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let bounds: Vec<usize> = rest.char_indices().map(|(i, _)| i).skip(1).chain(std::iter::once(rest.len())).collect();
        // binary search the largest boundary whose prefix fits (at least one char always taken)
        let (mut lo, mut hi) = (0usize, bounds.len() - 1);
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if tc.count(&rest[..bounds[mid]]) <= max {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let cut = bounds[lo];
        out.push(&rest[..cut]);
        rest = &rest[cut..];
    }
    out
}

/// Break `s` into slices that each fit `max`: sentences, then words, then characters.
fn fine_pieces<'a>(s: &'a str, tc: &dyn TokenCount, max: usize) -> Vec<&'a str> {
    let mut out = Vec::new();
    for sent in sentences(s) {
        if tc.count(sent) <= max {
            out.push(sent);
            continue;
        }
        for w in words(sent) {
            if tc.count(w) <= max {
                out.push(w);
            } else {
                out.extend(chars_fit(w, tc, max));
            }
        }
    }
    out
}

/// Greedy packing of consecutive pieces; each packed string is measured as a whole.
fn pack(pieces: &[&str], tc: &dyn TokenCount, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for p in pieces {
        if cur.is_empty() {
            cur.push_str(p);
            continue;
        }
        let cand = format!("{cur}{p}");
        if tc.count(&cand) <= max {
            cur = cand;
        } else {
            out.push(std::mem::take(&mut cur));
            cur.push_str(p);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn chunk(md: &str, tc: &dyn TokenCount, max: usize) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut group = 0usize;
    for sec in sections(md) {
        let heading = heading_of(sec);
        if tc.count(sec) <= max {
            out.push(Chunk { heading, text: sec.to_string(), split_part: None, group: None });
            continue;
        }
        let mut run: Vec<&str> = Vec::new(); // paragraphs that fit, waiting to be packed
        let flush = |run: &mut Vec<&str>, out: &mut Vec<Chunk>| {
            for t in pack(run, tc, max) {
                out.push(Chunk { heading: heading.clone(), text: t, split_part: None, group: None });
            }
            run.clear();
        };
        for p in paragraphs(sec) {
            if tc.count(p) <= max {
                run.push(p);
                continue;
            }
            flush(&mut run, &mut out);
            let parts = pack(&fine_pieces(p, tc, max), tc, max);
            let n = parts.len();
            for (i, t) in parts.into_iter().enumerate() {
                out.push(Chunk { heading: heading.clone(), text: t, split_part: Some((i + 1, n)), group: Some(group) });
            }
            group += 1;
        }
        flush(&mut run, &mut out);
    }
    out
}
