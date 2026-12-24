//! Hash memory: chunker, manifest writer, budgeter, loader. Real-token tests load the local models'
//! tokenizer.json (ZB_TOKENIZERS or D:\models\tokenizers) and FAIL if they are missing: never skipped.

use std::sync::OnceLock;
use zerobrain::hashmem::{
    self,
    budget::{self, Cand, Depth},
    chunker,
    manifest::{self, hash12, Entry, Manifest, Status},
    tokens::{HfTokens, TokenCount, Words},
    Paths, MAX_BLOCK_TOKENS,
};

fn real() -> &'static HfTokens {
    static T: OnceLock<HfTokens> = OnceLock::new();
    T.get_or_init(|| HfTokens::from_env().expect("real tokenizers required (set ZB_TOKENIZERS or install D:\\models\\tokenizers)"))
}

const TEMPLATE: &str = include_str!("../AGENT_MEMORY.md");

fn concat(cs: &[chunker::Chunk]) -> String {
    cs.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn tokenizers_are_the_two_local_models() {
    let names = real().names().join(" ");
    assert!(names.contains("qwen2.5-1.5b-instruct") && names.contains("lfm3-1.7b"), "{names}");
    // real BPE counts differ from word counts: a guard against silently using an approximation
    let s = "Bashundhara land: BDT 60 lakh to 1.1 crore per katha.";
    assert_ne!(real().count(s), Words.count(s));
}

#[test]
fn template_chunks_fit_and_reproduce_byte_for_byte() {
    let cs = chunker::chunk(TEMPLATE, real(), MAX_BLOCK_TOKENS);
    assert_eq!(concat(&cs), TEMPLATE);
    for c in &cs {
        let n = real().count(&c.text);
        assert!(n <= MAX_BLOCK_TOKENS, "{n} tokens in block under '{}'", c.heading);
    }
    assert!(cs.iter().any(|c| c.heading == "Persistent Context"));
}

#[test]
fn headers_inside_code_fences_do_not_split() {
    let md = "## A\ntext\n```\n## not a header\n```\nmore\n## B\nb\n";
    let s = chunker::sections(md);
    assert_eq!(s, vec!["## A\ntext\n```\n## not a header\n```\nmore\n", "## B\nb\n"]);
}

#[test]
fn oversized_section_splits_on_blank_lines_first() {
    let para = |w: &str| format!("{}\n\n", vec![w; 60].join(" "));
    let md = format!("## S\n{}{}{}", para("alpha"), para("beta"), para("gamma"));
    let cs = chunker::chunk(&md, &Words, 100);
    assert_eq!(concat(&cs), md);
    assert!(cs.iter().all(|c| c.split_part.is_none()), "blank-line splitting needs no split_part");
    assert!(cs.iter().all(|c| Words.count(&c.text) <= 100));
    assert!(cs.len() >= 3);
}

/// Stress Test 1: one `##` section over 300 real tokens, no blank lines.
#[test]
fn stress1_chunker_overflow_real_tokens() {
    let mut body = String::from("## Market notes\n");
    let mut i = 0;
    while real().count(&body) <= 330 {
        i += 1;
        body.push_str(&format!("Plot {i} in Bashundhara Block N lists at BDT {} lakh per katha and the seller says the papers are clean. ", 60 + i));
    }
    body.push_str("End of notes without a final full stop");
    assert!(real().count(&body) > 300);
    assert!(!body.contains("\n\n"));
    let cs = chunker::chunk(&body, real(), MAX_BLOCK_TOKENS);
    assert_eq!(concat(&cs), body, "byte-for-byte reconstruction");
    let n = cs.len();
    assert!(n >= 3);
    for (k, c) in cs.iter().enumerate() {
        let t = real().count(&c.text);
        assert!(t <= MAX_BLOCK_TOKENS, "chunk {k} has {t} real tokens");
        assert_eq!(c.split_part, Some((k + 1, n)), "split_part indices 1..=N with no gaps");
        assert_eq!(c.group, cs[0].group);
    }
}

#[test]
fn a_sentence_longer_than_the_cap_falls_back_to_words_then_chars() {
    let long_word = "x".repeat(2000);
    let md = format!("## W\n{} {}\n", "word ".repeat(400), long_word);
    let cs = chunker::chunk(&md, real(), MAX_BLOCK_TOKENS);
    assert_eq!(concat(&cs), md);
    assert!(cs.iter().all(|c| real().count(&c.text) <= MAX_BLOCK_TOKENS));
    let bengali = format!("## B\n{}\n", "জমির দলিল যাচাই করুন ".repeat(200));
    let cs = chunker::chunk(&bengali, real(), MAX_BLOCK_TOKENS);
    assert_eq!(concat(&cs), bengali);
    assert!(cs.iter().all(|c| real().count(&c.text) <= MAX_BLOCK_TOKENS));
}

fn entry(hash: &str, seq: u64, status: Status, hits: u32) -> Entry {
    Entry {
        hash: hash.into(),
        venture: "MRA".into(),
        kind: "fact".into(),
        tags: vec![],
        tokens: 1,
        hits,
        status,
        split_part: None,
        group: None,
        seq,
        heading: "h".into(),
        created: "2026-01-01".into(),
        last_hit: None,
        archived: false,
    }
}

/// Stress Test 5: two parallel writers, N entries each.
#[test]
fn stress5_concurrent_manifest_writes_lose_nothing() {
    const N: usize = 60;
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("manifest.json");
    let writer = |w: usize, path: std::path::PathBuf| {
        std::thread::spawn(move || {
            for i in 0..N {
                manifest::update(&path, |m| {
                    let seq = m.next_seq();
                    m.entries.push(entry(&hash12(&format!("w{w}-{i}")), seq, Status::Approved, 0));
                    Ok(())
                })
                .unwrap();
            }
        })
    };
    let (a, b) = (writer(1, path.clone()), writer(2, path.clone()));
    a.join().unwrap();
    b.join().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let m: Manifest = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(m.entries.len(), 2 * N);
    m.validate(None).unwrap();
    for w in 1..=2 {
        for i in 0..N {
            let h = hash12(&format!("w{w}-{i}"));
            assert!(m.entries.iter().any(|e| e.hash == h), "lost {w}-{i}");
        }
    }
    assert!(std::fs::read_dir(d.path()).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().ends_with(".tmp")), "no temp files left");
}

/// Stress Test 6: 900+ real tokens of matched blocks against the 600 quick cap.
#[test]
fn stress6_budgeter_evicts_pending_then_hits_then_order() {
    // 9 blocks of ~100-140 real tokens each
    let mut cands = Vec::new();
    let spec: [(Status, u32); 9] = [
        (Status::Approved, 5),
        (Status::Pending, 9),
        (Status::Approved, 1),
        (Status::Approved, 1),
        (Status::Pending, 0),
        (Status::Approved, 7),
        (Status::Approved, 0),
        (Status::Approved, 3),
        (Status::Approved, 0),
    ];
    for (i, (st, hits)) in spec.iter().enumerate() {
        let mut t = format!("Block {i}: ");
        while real().count(&t) < 100 {
            t.push_str("Gulshan rent sits between BDT 40,000 and 2.5 lakh a month for luxury flats. ");
        }
        let mut e = entry(&hash12(&t), (i + 1) as u64, *st, *hits);
        e.tokens = real().count(&t);
        cands.push(Cand { entry: e, text: t });
    }
    let total: usize = cands.iter().map(|c| c.entry.tokens).sum();
    assert!(total >= 900, "fixture has {total} tokens");
    let mut expected: Vec<(Status, u32, u64, String)> = cands.iter().map(|c| (c.entry.status, c.entry.hits, c.entry.seq, c.entry.hash.clone())).collect();
    expected.sort();
    let sel = budget::select(cands.clone(), Depth::Quick.cap(), real());
    assert!(sel.tokens <= 600, "{} tokens loaded", sel.tokens);
    let joined: String = sel.kept.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(budget::JOIN);
    assert_eq!(real().count(&joined), sel.tokens);
    let exp: Vec<String> = expected.iter().map(|x| x.3.clone()).collect();
    assert_eq!(sel.evicted, exp[..sel.evicted.len()].to_vec(), "eviction follows pending -> hits -> insertion order");
    assert_eq!(sel.evicted[0], cands[4].entry.hash, "pending with 0 hits goes first");
    assert_eq!(sel.evicted[1], cands[1].entry.hash, "then the other pending block");
    // minimal: putting back the last evicted block would break the cap
    let mut back = sel.kept.clone();
    back.push(cands.iter().find(|c| c.entry.hash == *sel.evicted.last().unwrap()).unwrap().clone());
    back.sort_by_key(|c| c.entry.seq);
    let j: String = back.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(budget::JOIN);
    assert!(real().count(&j) > 600);
    // kept blocks come back in manifest order
    assert!(sel.kept.windows(2).all(|w| w[0].entry.seq < w[1].entry.seq));
    // deep cap keeps everything
    assert!(budget::select(cands, Depth::Deep.cap(), real()).evicted.is_empty());
}

#[test]
fn split_parts_are_budgeted_and_loaded_together_in_order() {
    let d = tempfile::tempdir().unwrap();
    let mem = d.path().join("AGENT_MEMORY.md");
    let mut body = String::from("## Persistent Context\n");
    while real().count(&body) < 320 {
        body.push_str("Khas land is government land, and the deposit is stuck when the khatian shows it. ");
    }
    body.push('\n');
    std::fs::write(&mem, &body).unwrap();
    let paths = Paths::new(d.path());
    let prop = hashmem::propose(&body, &Manifest::default(), real(), "2026-12-09").unwrap();
    assert!(prop.len() >= 3 && prop.iter().all(|(e, _)| e.split_part.is_some()));
    let m = hashmem::commit(&paths, &prop).unwrap();
    m.validate(Some(&paths.blocks)).unwrap();
    let l = hashmem::load_context(&paths, "what about khas land deposits", Depth::Deep, real(), "2026-12-10").unwrap();
    assert_eq!(l.text.replace(budget::JOIN, ""), body.replace(budget::JOIN, ""), "whole paragraph, in order");
    let after = Manifest::load(&paths.manifest).unwrap();
    assert!(after.entries.iter().all(|e| e.hits == 1 && e.last_hit.as_deref() == Some("2026-12-10")));
    // quick cap (600) still fits it; a cap below its size drops the whole group, never half of it
    let cands: Vec<Cand> = prop.iter().map(|(e, t)| Cand { entry: e.clone(), text: t.clone() }).collect();
    let sel = budget::select(cands, 100, real());
    assert!(sel.kept.is_empty() && sel.evicted.len() == prop.len());
}

#[test]
fn validate_catches_tampering_and_broken_groups() {
    let d = tempfile::tempdir().unwrap();
    let paths = Paths::new(d.path());
    let prop = hashmem::propose(TEMPLATE, &Manifest::default(), real(), "2026-12-09").unwrap();
    let m = hashmem::commit(&paths, &prop).unwrap();
    m.validate(Some(&paths.blocks)).unwrap();
    let victim = paths.blocks.join(format!("{}.md", m.entries[0].hash));
    std::fs::write(&victim, "tampered").unwrap();
    assert!(m.validate(Some(&paths.blocks)).is_err());
    let mut bad = Manifest::default();
    bad.entries.push(entry("aaaaaaaaaaaa", 1, Status::Approved, 0));
    bad.entries.push(entry("aaaaaaaaaaaa", 2, Status::Approved, 0));
    assert!(bad.validate(None).is_err(), "duplicate hash");
    let mut g = Manifest::default();
    let mut e1 = entry("bbbbbbbbbbbb", 1, Status::Approved, 0);
    e1.split_part = Some("1|3".into());
    e1.group = Some("g".into());
    let mut e3 = entry("cccccccccccc", 2, Status::Approved, 0);
    e3.split_part = Some("3|3".into());
    e3.group = Some("g".into());
    g.entries = vec![e1, e3];
    assert!(g.validate(None).is_err(), "gap in split parts");
}

#[test]
fn queue_format_is_protocol_and_task_blocks_get_useful_tags() {
    let md = "## Resonance Order Queue\n\nTask block format:\n\n```markdown\n### [TASK-20260101-120000] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER\n- **Directive:** What to do.\n```\n\n### [TASK-20261208-171040] | Status: COMPLETED | Author: TELEGRAM_USER\n- **Workspace:** `/home/muneem/zb/scratch-repo`\n- **Directive:** create a file hello.txt saying hi\n- **Result:** done\n";
    let p = hashmem::propose(md, &Manifest::default(), real(), "2026-12-09").unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].0.kind, "protocol");
    assert_eq!(p[1].0.kind, "task");
    assert_eq!(p[1].0.tags, vec!["completed", "hello", "scratch-repo", "task"]);
}

#[test]
fn recommit_is_idempotent_and_keeps_hits() {
    let d = tempfile::tempdir().unwrap();
    let paths = Paths::new(d.path());
    let prop = hashmem::propose(TEMPLATE, &Manifest::default(), real(), "2026-12-09").unwrap();
    hashmem::commit(&paths, &prop).unwrap();
    manifest::update(&paths.manifest, |m| {
        m.entries[0].hits = 4;
        Ok(())
    })
    .unwrap();
    let existing = Manifest::load(&paths.manifest).unwrap();
    let again = hashmem::propose(TEMPLATE, &existing, real(), "2026-12-20").unwrap();
    let m2 = hashmem::commit(&paths, &again).unwrap();
    assert_eq!(m2.entries.len(), existing.entries.len());
    assert_eq!(m2.entries[0].hits, 4);
    assert_eq!(m2.entries[0].created, "2026-12-09");
}

#[test]
fn archive_moves_cold_blocks_and_never_deletes() {
    let d = tempfile::tempdir().unwrap();
    let paths = Paths::new(d.path());
    let prop = hashmem::propose(TEMPLATE, &Manifest::default(), real(), "2026-01-01").unwrap();
    hashmem::commit(&paths, &prop).unwrap();
    manifest::update(&paths.manifest, |m| {
        m.entries[0].hits = 5; // popular: stays
        if m.entries.len() > 1 {
            m.entries[1].last_hit = Some("2026-11-30".into()); // recent hit: stays
        }
        Ok(())
    })
    .unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
    let moved = manifest::archive_stale(&paths.manifest, &paths.blocks, today, 90).unwrap();
    let m = Manifest::load(&paths.manifest).unwrap();
    assert_eq!(moved.len(), m.entries.len() - 2.min(m.entries.len()));
    for h in &moved {
        assert!(paths.blocks.join("archived").join(format!("{h}.md")).is_file(), "archived, not deleted");
        assert!(!paths.blocks.join(format!("{h}.md")).exists());
    }
    m.validate(Some(&paths.blocks)).unwrap();
    assert!(!m.entries[0].archived);
}
