//! Pure (no I/O) parser / serialiser / state machine for `AGENT_MEMORY.md`.
//!
//! The document is a `Vec<Segment>`: untouched `Raw` text (Persistent Context, comments,
//! headings...) and parsed `Task` blocks. Only tasks that were modified are re-serialised, so
//! everything else — including blocks written by Claude Code — round-trips byte for byte.

use chrono::{DateTime, NaiveDateTime, Utc};
use std::fmt;

pub const QUEUE_HEADING: &str = "## Resonance Order Queue";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    PendingClaude,
    InProgress,
    PendingDaemon,
    Completed,
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::PendingClaude => "PENDING_CLAUDE",
            Status::InProgress => "IN_PROGRESS",
            Status::PendingDaemon => "PENDING_DAEMON",
            Status::Completed => "COMPLETED",
            Status::Failed => "FAILED",
        }
    }
    pub fn parse(s: &str) -> Option<Status> {
        Some(match s {
            "PENDING_CLAUDE" => Status::PendingClaude,
            "IN_PROGRESS" => Status::InProgress,
            "PENDING_DAEMON" => Status::PendingDaemon,
            "COMPLETED" => Status::Completed,
            "FAILED" => Status::Failed,
            _ => return None,
        })
    }
    pub fn is_terminal(self) -> bool {
        matches!(self, Status::Completed | Status::Failed)
    }
    /// Legal transitions. Terminal states are final (a finished task is never reopened;
    /// create a new task instead) — this is what keeps the loop a DAG.
    pub fn can_transition_to(self, to: Status) -> bool {
        use Status::*;
        matches!(
            (self, to),
            (PendingClaude, InProgress)
                | (PendingClaude, Completed)
                | (PendingClaude, Failed)
                | (InProgress, Completed)
                | (InProgress, Failed)
                | (PendingDaemon, Completed)
                | (PendingDaemon, Failed)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Author {
    TelegramUser,
    ZeroclawDaemon,
    ClaudeCode,
}

impl Author {
    pub fn as_str(self) -> &'static str {
        match self {
            Author::TelegramUser => "TELEGRAM_USER",
            Author::ZeroclawDaemon => "ZEROCLAW_DAEMON",
            Author::ClaudeCode => "CLAUDE_CODE",
        }
    }
    pub fn parse(s: &str) -> Option<Author> {
        Some(match s {
            "TELEGRAM_USER" => Author::TelegramUser,
            "ZEROCLAW_DAEMON" => Author::ZeroclawDaemon,
            "CLAUDE_CODE" => Author::ClaudeCode,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// Empty file: almost always a torn read while another writer is mid-save. Retryable.
    Empty,
    /// A task block without a Directive: truncated write. Retryable.
    Incomplete(String),
}

impl ParseError {
    pub fn is_retryable(&self) -> bool {
        true
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Empty => write!(f, "memory file is empty (torn read?)"),
            ParseError::Incomplete(id) => write!(f, "task {id} has no Directive (torn read?)"),
        }
    }
}
impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionError {
    NotFound(String),
    Illegal { id: String, from: Status, to: Status },
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransitionError::NotFound(id) => write!(f, "task {id} not found"),
            TransitionError::Illegal { id, from, to } => {
                write!(f, "illegal transition for {id}: {} -> {}", from.as_str(), to.as_str())
            }
        }
    }
}
impl std::error::Error for TransitionError {}

#[derive(Debug, Clone)]
pub struct Task {
    pub id: String, // e.g. "TASK-20260101-120000" (optionally "-2" suffix)
    pub status: Status,
    pub author: Author,
    pub workspace: String,
    pub directive: String,
    pub result: String,
    /// Optional extension fields (see CLAUDE.md): who made the last transition,
    /// and the structured action for PENDING_DAEMON tasks.
    pub updated_by: Option<String>,
    pub action: Option<String>,
    pub args: Option<String>,
    /// Unknown `- **Key:** value` fields, preserved in order.
    pub extra: Vec<(String, String)>,
    /// Prose between the header and the first field (kept so re-serialising never loses it).
    pub preamble: String,
    /// The block had no `Result` field: possibly a half-written block, so writers should
    /// not rewrite the file while the file is still fresh.
    pub missing_result: bool,
    /// Original text; `Some` while unmodified so serialisation is byte-identical.
    raw: Option<String>,
}

impl Task {
    pub fn new(id: String, status: Status, author: Author, workspace: &str, directive: &str) -> Task {
        Task {
            id,
            status,
            author,
            workspace: workspace.to_string(),
            directive: directive.to_string(),
            result: "-".to_string(),
            updated_by: None,
            action: None,
            args: None,
            extra: Vec::new(),
            preamble: String::new(),
            missing_result: false,
            raw: None,
        }
    }

    /// Creation time encoded in the id (UTC).
    pub fn created_at(&self) -> Option<DateTime<Utc>> {
        let stamp = self.id.get(5..20)?;
        NaiveDateTime::parse_from_str(stamp, "%Y%m%d-%H%M%S")
            .ok()
            .map(|n| n.and_utc())
    }

    pub fn serialize(&self) -> String {
        if let Some(raw) = &self.raw {
            return raw.clone();
        }
        let mut out = format!(
            "### [{}] | Status: {} | Author: {}\n",
            self.id,
            self.status.as_str(),
            self.author.as_str()
        );
        if !self.preamble.is_empty() {
            out.push_str(&self.preamble);
            out.push('\n');
        }
        push_field(&mut out, "Workspace", &format!("`{}`", self.workspace.trim_matches('`')));
        push_field(&mut out, "Directive", &self.directive);
        push_field(&mut out, "Result", &self.result);
        if let Some(v) = &self.updated_by {
            push_field(&mut out, "Updated-By", v);
        }
        if let Some(v) = &self.action {
            push_field(&mut out, "Action", v);
        }
        if let Some(v) = &self.args {
            push_field(&mut out, "Args", v);
        }
        for (k, v) in &self.extra {
            push_field(&mut out, k, v);
        }
        out.push('\n');
        out
    }

    /// Workspace with the markdown backticks removed.
    pub fn workspace_path(&self) -> &str {
        self.workspace.trim().trim_matches('`')
    }
}

fn push_field(out: &mut String, key: &str, value: &str) {
    // Multi-line values (and anything containing a fence) always start on their own indented
    // line, so a fence can never sit on a `- **Key:**` line and confuse block detection.
    let multi = value.contains('\n') || value.contains("```") || value.contains("~~~");
    if !multi {
        if value.is_empty() {
            out.push_str(&format!("- **{key}:**\n"));
        } else {
            out.push_str(&format!("- **{key}:** {value}\n"));
        }
        return;
    }
    out.push_str(&format!("- **{key}:**\n"));
    let mut fences = 0;
    for l in value.lines() {
        if is_fence(l) {
            fences += 1;
        }
        if l.is_empty() {
            out.push('\n');
        } else {
            out.push_str("  ");
            out.push_str(l);
            out.push('\n');
        }
    }
    if fences % 2 == 1 {
        out.push_str("  ```\n"); // never leave a dangling fence in the file
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Segment {
    Raw(String),
    Task(Task),
}

#[derive(Debug, Clone, Default)]
pub struct Document {
    pub segments: Vec<Segment>,
    /// Header-looking lines that could not be parsed (kept as raw text).
    pub warnings: Vec<String>,
}

fn is_fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

/// Strict header: `### [TASK-...] | Status: <S> | Author: <A>`.
fn parse_header(line: &str) -> Option<(String, Status, Author)> {
    let rest = line.trim_end().strip_prefix("### [")?;
    let (id, rest) = rest.split_once(']')?;
    if !id.starts_with("TASK-") || id.len() < 20 || id.contains(char::is_whitespace) {
        return None;
    }
    let mut parts = rest.split('|').map(str::trim);
    if !parts.next()?.is_empty() {
        return None;
    }
    let status = Status::parse(parts.next()?.strip_prefix("Status:")?.trim())?;
    let author = Author::parse(parts.next()?.strip_prefix("Author:")?.trim())?;
    if parts.next().is_some() {
        return None;
    }
    Some((id.to_string(), status, author))
}

fn looks_like_header(line: &str) -> bool {
    line.starts_with("### [TASK-")
}

fn field_key(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("- **")?;
    let (key, val) = rest.split_once(":**")?;
    if key.is_empty() || key.contains('*') {
        return None;
    }
    Some((key, val.strip_prefix(' ').unwrap_or(val).trim_end_matches('\r')))
}

fn parse_task(block: &str, id: String, status: Status, author: Author) -> Result<Task, ParseError> {
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut preamble: Vec<&str> = Vec::new();
    let mut in_fence = false;
    for line in block.split_inclusive('\n').skip(1) {
        let l = line.trim_end_matches(['\n', '\r']);
        if !in_fence {
            if let Some((k, v)) = field_key(l) {
                fields.push((k.to_string(), v.to_string()));
                if is_fence(v) {
                    in_fence = true;
                }
                continue;
            }
        }
        if is_fence(l) {
            in_fence = !in_fence;
        }
        if let Some((_, v)) = fields.last_mut() {
            let stripped = l.strip_prefix("  ").unwrap_or(l.strip_prefix(' ').unwrap_or(l));
            v.push('\n');
            v.push_str(stripped);
        } else {
            preamble.push(l);
        }
    }
    let mut task = Task::new(id.clone(), status, author, "", "");
    let mut have_directive = false;
    let mut have_result = false;
    task.result = String::new();
    for (k, v) in fields {
        let v = v.trim_matches('\n').to_string();
        match k.as_str() {
            "Workspace" => task.workspace = v.trim().trim_matches('`').to_string(),
            "Directive" => {
                task.directive = v;
                have_directive = true;
            }
            "Result" => {
                task.result = v;
                have_result = true;
            }
            "Updated-By" => task.updated_by = Some(v),
            "Action" => task.action = Some(v),
            "Args" => task.args = Some(v),
            _ => task.extra.push((k, v)),
        }
    }
    if !have_directive || task.directive.trim().is_empty() {
        return Err(ParseError::Incomplete(id));
    }
    task.missing_result = !have_result;
    task.preamble = preamble.join("\n").trim_matches('\n').to_string();
    task.raw = Some(block.to_string());
    Ok(task)
}

impl Document {
    /// Parse leniently: a malformed or duplicate block is kept as raw text plus a warning
    /// (so one bad block can never wedge the whole queue). Only an *empty* file is an error
    /// (that is what a torn read looks like).
    pub fn parse(text: &str) -> Result<Document, ParseError> {
        if text.trim().is_empty() {
            return Err(ParseError::Empty);
        }
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let mut offsets = Vec::with_capacity(lines.len() + 1);
        let mut pos = 0;
        for l in &lines {
            offsets.push(pos);
            pos += l.len();
        }
        offsets.push(pos);

        // Pass 1. Fences are tracked only in raw regions (Persistent Context etc.). Inside a
        // task block a column-0 strict header or column-0 heading ALWAYS ends the block: our
        // writer indents every continuation line, so a column-0 header is never value text.
        let mut in_fence = false;
        let mut in_block = false;
        let mut starts: Vec<(usize, (String, Status, Author))> = Vec::new();
        let mut boundaries: Vec<usize> = Vec::new();
        let mut warnings = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let line = l.trim_end_matches(['\n', '\r']);
            if in_block {
                if looks_like_header(line) {
                    match parse_header(line) {
                        Some(h) => starts.push((i, h)),
                        None => warnings.push(format!("malformed task header: {}", line.chars().take(80).collect::<String>())),
                    }
                } else if line.starts_with("## ") || line.starts_with("# ") {
                    boundaries.push(i);
                    in_block = false;
                    in_fence = false;
                }
                continue;
            }
            if is_fence(line) {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            if looks_like_header(line) {
                match parse_header(line) {
                    Some(h) => {
                        starts.push((i, h));
                        in_block = true;
                    }
                    None => warnings.push(format!("malformed task header: {}", line.chars().take(80).collect::<String>())),
                }
            }
        }

        let mut doc = Document { segments: Vec::new(), warnings };
        let mut seen = std::collections::HashSet::new();
        let mut cursor = 0usize;
        for (n, (line_idx, (id, status, author))) in starts.iter().enumerate() {
            let start_byte = offsets[*line_idx];
            let next_header = starts.get(n + 1).map(|s| s.0).unwrap_or(lines.len());
            let end_line = boundaries
                .iter()
                .copied()
                .find(|b| *b > *line_idx)
                .map(|b| b.min(next_header))
                .unwrap_or(next_header);
            let end_byte = offsets[end_line];
            if start_byte > cursor {
                doc.segments.push(Segment::Raw(text[cursor..start_byte].to_string()));
            }
            let block = &text[start_byte..end_byte];
            if !seen.insert(id.clone()) {
                doc.warnings.push(format!("{id}: duplicate task id, later block ignored"));
                doc.segments.push(Segment::Raw(block.to_string()));
            } else {
                match parse_task(block, id.clone(), *status, *author) {
                    Ok(t) => doc.segments.push(Segment::Task(t)),
                    Err(_) => {
                        doc.warnings.push(format!("{id}: malformed block (no Directive), ignored"));
                        doc.segments.push(Segment::Raw(block.to_string()));
                    }
                }
            }
            cursor = end_byte;
        }
        if cursor < text.len() {
            doc.segments.push(Segment::Raw(text[cursor..].to_string()));
        }
        Ok(doc)
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for s in &self.segments {
            match s {
                Segment::Raw(r) => out.push_str(r),
                Segment::Task(t) => out.push_str(&t.serialize()),
            }
        }
        out
    }

    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.segments.iter().filter_map(|s| match s {
            Segment::Task(t) => Some(t),
            _ => None,
        })
    }

    pub fn get(&self, id: &str) -> Option<&Task> {
        self.tasks().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.segments.iter_mut().find_map(|s| match s {
            Segment::Task(t) if t.id == id => Some(t),
            _ => None,
        })
    }

    /// Unique id for `now`: `TASK-YYYYMMDD-HHMMSS`, with `-2`, `-3`... on collision.
    pub fn new_id(&self, now: DateTime<Utc>) -> String {
        let base = format!("TASK-{}", now.format("%Y%m%d-%H%M%S"));
        if self.get(&base).is_none() {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|c| self.get(c).is_none())
            .unwrap()
    }

    /// Apply a state transition, enforcing the state machine. Marks the task dirty.
    pub fn transition(
        &mut self,
        id: &str,
        to: Status,
        updated_by: Author,
        result: Option<&str>,
    ) -> Result<(), TransitionError> {
        let t = self.get_mut(id).ok_or_else(|| TransitionError::NotFound(id.to_string()))?;
        if !t.status.can_transition_to(to) {
            return Err(TransitionError::Illegal { id: id.to_string(), from: t.status, to });
        }
        t.status = to;
        t.updated_by = Some(updated_by.as_str().to_string());
        if let Some(r) = result {
            t.result = r.to_string();
        }
        t.raw = None;
        Ok(())
    }

    /// Append a task at the end of the queue section (creating the section if missing).
    pub fn append_task(&mut self, task: Task) {
        // After the last task, if any.
        if let Some(idx) = self.segments.iter().rposition(|s| matches!(s, Segment::Task(_))) {
            self.ensure_trailing_newline(idx);
            self.segments.insert(idx + 1, Segment::Task(task));
            return;
        }
        // Otherwise right after the queue heading's section.
        for i in 0..self.segments.len() {
            let Segment::Raw(raw) = &self.segments[i] else { continue };
            if let Some(h) = raw.find(QUEUE_HEADING) {
                let after_heading = raw[h..].find('\n').map(|n| h + n + 1).unwrap_or(raw.len());
                // End of the section: next "## " heading after ours, else end of segment.
                let mut at = raw.len();
                let mut off = after_heading;
                for l in raw[after_heading..].split_inclusive('\n') {
                    if l.starts_with("## ") || l.starts_with("# ") {
                        at = off;
                        break;
                    }
                    off += l.len();
                }
                let (head, tail) = (raw[..at].to_string(), raw[at..].to_string());
                let mut head = head;
                if !head.ends_with('\n') {
                    head.push('\n');
                }
                if !head.ends_with("\n\n") {
                    head.push('\n');
                }
                self.segments[i] = Segment::Raw(head);
                self.segments.insert(i + 1, Segment::Task(task));
                if !tail.is_empty() {
                    self.segments.insert(i + 2, Segment::Raw(tail));
                }
                return;
            }
        }
        // No queue section at all.
        let mut tail = String::new();
        if let Some(Segment::Raw(r)) = self.segments.last() {
            if !r.ends_with('\n') {
                tail.push('\n');
            }
        }
        tail.push_str(&format!("\n{QUEUE_HEADING}\n\n"));
        self.segments.push(Segment::Raw(tail));
        self.segments.push(Segment::Task(task));
    }

    fn ensure_trailing_newline(&mut self, idx: usize) {
        if let Segment::Task(t) = &mut self.segments[idx] {
            let s = t.serialize();
            if !s.ends_with("\n\n") {
                let mut s = s;
                if !s.ends_with('\n') {
                    s.push('\n');
                }
                s.push('\n');
                t.raw = Some(s);
            }
        }
    }

    /// Remove and return terminal tasks older than `cutoff` (by id timestamp).
    pub fn drain_old_terminal(&mut self, cutoff: DateTime<Utc>, can_archive: &dyn Fn(&Task) -> bool) -> Vec<Task> {
        let mut removed = Vec::new();
        let mut keep = Vec::with_capacity(self.segments.len());
        for s in self.segments.drain(..) {
            match s {
                Segment::Task(t)
                    if t.status.is_terminal() && t.created_at().is_some_and(|c| c < cutoff) && can_archive(&t) =>
                {
                    removed.push(t)
                }
                other => keep.push(other),
            }
        }
        self.segments = keep;
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Agent Memory\n\n## Persistent Context\n\n- Owner prefers Rust.\n```\n### [TASK-20200101-000000] | Status: PENDING_CLAUDE | Author: CLAUDE_CODE\n```\n\n## Resonance Order Queue\n\n### [TASK-20260101-120000] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER\n- **Workspace:** `/work/app`\n- **Directive:** fix the bug\n  second line\n- **Result:** -\n\n### [TASK-20260101-120500] | Status: COMPLETED | Author: CLAUDE_CODE\n- **Workspace:** `/work/app`\n- **Directive:** do x\n- **Result:** done\n";

    #[test]
    fn round_trip_is_byte_identical() {
        let doc = Document::parse(SAMPLE).unwrap();
        assert_eq!(doc.serialize(), SAMPLE);
        assert_eq!(doc.tasks().count(), 2, "fenced header must not be a task");
    }

    #[test]
    fn multiline_directive_parsed() {
        let doc = Document::parse(SAMPLE).unwrap();
        let t = doc.get("TASK-20260101-120000").unwrap();
        assert_eq!(t.directive, "fix the bug\nsecond line");
        assert_eq!(t.workspace, "/work/app");
    }

    #[test]
    fn transition_only_touches_target_block() {
        let mut doc = Document::parse(SAMPLE).unwrap();
        doc.transition("TASK-20260101-120000", Status::InProgress, Author::ZeroclawDaemon, None)
            .unwrap();
        let out = doc.serialize();
        assert!(out.contains("Status: IN_PROGRESS | Author: TELEGRAM_USER"));
        assert!(out.contains("- **Updated-By:** ZEROCLAW_DAEMON"));
        // Persistent context and the other task are untouched.
        assert!(out.starts_with(&SAMPLE[..SAMPLE.find("### [TASK-20260101-120000]").unwrap()]));
        assert!(out.ends_with(&SAMPLE[SAMPLE.find("### [TASK-20260101-120500]").unwrap()..]));
        // And it re-parses to the same state.
        let again = Document::parse(&out).unwrap();
        assert_eq!(again.get("TASK-20260101-120000").unwrap().status, Status::InProgress);
        assert_eq!(again.get("TASK-20260101-120000").unwrap().directive, "fix the bug\nsecond line");
    }

    #[test]
    fn state_machine_rejects_illegal_transitions() {
        let mut doc = Document::parse(SAMPLE).unwrap();
        let e = doc
            .transition("TASK-20260101-120500", Status::PendingClaude, Author::ZeroclawDaemon, None)
            .unwrap_err();
        assert!(matches!(e, TransitionError::Illegal { .. }));
        assert!(doc
            .transition("TASK-nope", Status::Failed, Author::ZeroclawDaemon, None)
            .is_err());
        // Full legal chain.
        let id = "TASK-20260101-120000";
        doc.transition(id, Status::InProgress, Author::ClaudeCode, None).unwrap();
        doc.transition(id, Status::Completed, Author::ClaudeCode, Some("ok")).unwrap();
        assert!(doc.transition(id, Status::Failed, Author::ZeroclawDaemon, None).is_err());
    }

    #[test]
    fn directive_with_fenced_header_does_not_split() {
        let mut doc = Document::parse(SAMPLE).unwrap();
        let id = doc.new_id(Utc::now());
        let directive = "explain this:\n```\n### [TASK-20990101-000000] | Status: PENDING_CLAUDE | Author: CLAUDE_CODE\n## fake heading\n```\nthanks";
        doc.append_task(Task::new(id.clone(), Status::PendingClaude, Author::TelegramUser, "/w", directive));
        let reparsed = Document::parse(&doc.serialize()).unwrap();
        assert_eq!(reparsed.tasks().count(), 3);
        assert_eq!(reparsed.get(&id).unwrap().directive, directive);
    }

    #[test]
    fn id_collisions_get_suffix() {
        let mut doc = Document::parse(SAMPLE).unwrap();
        let now = NaiveDateTime::parse_from_str("20260101-120000", "%Y%m%d-%H%M%S").unwrap().and_utc();
        let a = doc.new_id(now);
        assert_eq!(a, "TASK-20260101-120000-2");
        doc.append_task(Task::new(a.clone(), Status::PendingClaude, Author::TelegramUser, "/w", "d"));
        assert_eq!(doc.new_id(now), "TASK-20260101-120000-3");
    }

    #[test]
    fn torn_reads_are_retryable_errors() {
        assert_eq!(Document::parse("").unwrap_err(), ParseError::Empty);
        // A truncated block is quarantined (kept as raw text), never fatal and never lost.
        let torn = "## Resonance Order Queue\n\n### [TASK-20260101-120000] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER\n- **Work";
        let d = Document::parse(torn).unwrap();
        assert_eq!(d.tasks().count(), 0);
        assert_eq!(d.warnings.len(), 1);
        assert_eq!(d.serialize(), torn);
    }

    #[test]
    fn append_into_empty_queue_keeps_later_sections() {
        let text = "## Persistent Context\nfacts\n\n## Resonance Order Queue\n\n## Notes\nkeep me\n";
        let mut doc = Document::parse(text).unwrap();
        doc.append_task(Task::new("TASK-20260101-000000".into(), Status::PendingClaude, Author::TelegramUser, "/w", "d"));
        let out = doc.serialize();
        let q = out.find("TASK-20260101-000000").unwrap();
        assert!(out.find("## Resonance Order Queue").unwrap() < q);
        assert!(q < out.find("## Notes").unwrap());
        assert!(out.ends_with("keep me\n"));
    }

    #[test]
    fn archive_drains_only_old_terminal() {
        let mut doc = Document::parse(SAMPLE).unwrap();
        let cutoff = NaiveDateTime::parse_from_str("20260102-000000", "%Y%m%d-%H%M%S").unwrap().and_utc();
        let removed = doc.drain_old_terminal(cutoff, &|_| true);
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].id, "TASK-20260101-120500");
        assert!(doc.get("TASK-20260101-120000").is_some()); // pending stays
    }

    #[test]
    fn fenced_directive_from_telegram_does_not_swallow_next_task() {
        let mut doc = Document::parse("## Resonance Order Queue\n\n").unwrap();
        let d1 = "fix this:\n```\nls\n```\nthanks";
        doc.append_task(Task::new("TASK-20260101-000001".into(), Status::PendingClaude, Author::TelegramUser, "/w", d1));
        doc.append_task(Task::new("TASK-20260101-000002".into(), Status::PendingClaude, Author::TelegramUser, "/w", "second"));
        let re = Document::parse(&doc.serialize()).unwrap();
        assert_eq!(re.tasks().count(), 2);
        assert_eq!(re.get("TASK-20260101-000001").unwrap().directive, d1);
        // and after a transition + reparse
        let mut re = re;
        re.transition("TASK-20260101-000001", Status::InProgress, Author::ZeroclawDaemon, None).unwrap();
        let re2 = Document::parse(&re.serialize()).unwrap();
        assert_eq!(re2.tasks().count(), 2);
        assert_eq!(re2.get("TASK-20260101-000001").unwrap().directive, d1);
    }

    #[test]
    fn unclosed_fence_in_result_is_contained() {
        let text = "## Resonance Order Queue\n\n### [TASK-20260101-000001] | Status: COMPLETED | Author: CLAUDE_CODE\n- **Workspace:** `/w`\n- **Directive:** a\n- **Result:** see\n```\noops never closed\n\n### [TASK-20260101-000002] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER\n- **Workspace:** `/w`\n- **Directive:** b\n- **Result:** -\n";
        let d = Document::parse(text).unwrap();
        assert_eq!(d.tasks().count(), 2, "later task must not be swallowed");
        assert_eq!(d.get("TASK-20260101-000002").unwrap().status, Status::PendingClaude);
        // Rewriting a value with an odd number of fences closes it.
        let mut d = d;
        d.get_mut("TASK-20260101-000001").unwrap().result = "see\n```\nunclosed".into();
        d.transition("TASK-20260101-000001", Status::Failed, Author::ZeroclawDaemon, None).unwrap_err();
        let t = d.get_mut("TASK-20260101-000002").unwrap();
        t.result = "x\n```\nunclosed".into();
        d.transition("TASK-20260101-000002", Status::Failed, Author::ZeroclawDaemon, None).unwrap();
        let out = d.serialize();
        assert_eq!(Document::parse(&out).unwrap().tasks().count(), 2);
    }

    #[test]
    fn missing_result_flagged_and_malformed_block_quarantined() {
        let text = "## Resonance Order Queue\n\n### [TASK-20260101-000001] | Status: PENDING_DAEMON | Author: CLAUDE_CODE\n- **Action:** notify\n- **Args:** hi\n\n### [TASK-20260101-000002] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER\n- **Workspace:** `/w`\n- **Directive:** ok\n";
        let d = Document::parse(text).unwrap();
        assert_eq!(d.tasks().count(), 1, "block without Directive is quarantined");
        assert!(d.warnings[0].contains("TASK-20260101-000001"));
        assert!(d.get("TASK-20260101-000002").unwrap().missing_result);
        assert_eq!(d.serialize(), text);
        let mut d = d;
        d.append_task(Task::new("TASK-20260101-000003".into(), Status::PendingClaude, Author::TelegramUser, "/w", "new"));
        assert_eq!(Document::parse(&d.serialize()).unwrap().tasks().count(), 2, "append works with a malformed block present");
    }

    #[test]
    fn duplicate_ids_are_flagged_and_do_not_shadow() {
        let blk = |st: &str, d: &str| format!("### [TASK-20260101-130000] | Status: {st} | Author: CLAUDE_CODE\n- **Workspace:** `/w`\n- **Directive:** {d}\n- **Result:** -\n\n");
        let text = format!("## Resonance Order Queue\n\n{}{}", blk("PENDING_CLAUDE", "first"), blk("PENDING_CLAUDE", "second"));
        let d = Document::parse(&text).unwrap();
        assert_eq!(d.tasks().count(), 1);
        assert_eq!(d.get("TASK-20260101-130000").unwrap().directive, "first");
        assert!(d.warnings.iter().any(|w| w.contains("duplicate")));
        assert_eq!(d.serialize(), text);
    }

    #[test]
    fn prose_before_fields_survives_transition() {
        let text = "## Resonance Order Queue\n\n### [TASK-20260101-000001] | Status: PENDING_CLAUDE | Author: CLAUDE_CODE\nSome prose note.\n- **Workspace:** `/w`\n- **Directive:** d\n- **Result:** -\n";
        let mut d = Document::parse(text).unwrap();
        d.transition("TASK-20260101-000001", Status::InProgress, Author::ZeroclawDaemon, None).unwrap();
        assert!(d.serialize().contains("Some prose note."));
    }

    #[test]
    fn crlf_and_unicode_and_huge_values_parse() {
        let text = "## Resonance Order Queue\r\n\r\n### [TASK-20260101-000001] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER\r\n- **Workspace:** `/w`\r\n- **Directive:** déjà vu 日本語 🚀\r\n- **Result:** -\r\n";
        let d = Document::parse(text).unwrap();
        assert!(d.get("TASK-20260101-000001").unwrap().directive.starts_with("déjà vu 日本語"));
        let big = "x".repeat(2_000_000);
        let mut d = Document::parse("## Resonance Order Queue\n\n").unwrap();
        d.append_task(Task::new("TASK-20260101-000009".into(), Status::PendingClaude, Author::TelegramUser, "/w", &big));
        assert_eq!(Document::parse(&d.serialize()).unwrap().get("TASK-20260101-000009").unwrap().directive.len(), big.len());
    }
}
