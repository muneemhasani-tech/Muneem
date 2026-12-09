//! hashmem: build, validate and query the hash memory next to AGENT_MEMORY.md.
//!   hashmem propose            print the proposed manifest (nothing written)
//!   hashmem commit             write blocks/ and manifest.json
//!   hashmem validate           check manifest schema, block files and hashes, 150-token limit
//!   hashmem load <query> [--deep]
//!   hashmem archive            move blocks with <3 hits and no hit in 90 days to blocks/archived/
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use zerobrain::hashmem::{self, budget::Depth, manifest::Manifest, tokens::{HfTokens, TokenCount}, Paths};

fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let mem = PathBuf::from(std::env::var("AGENT_MEMORY_PATH").context("AGENT_MEMORY_PATH not set")?);
    let paths = Paths::new(mem.parent().context("memory path has no parent")?);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tc = HfTokens::from_env()?;
    match args.first().map(String::as_str) {
        Some("propose") | Some("commit") => {
            let md = std::fs::read_to_string(&mem)?;
            let existing = Manifest::load(&paths.manifest)?;
            let proposal = hashmem::propose(&md, &existing, &tc, &today)?;
            let total: usize = proposal.iter().map(|(_, t)| t.len()).sum();
            eprintln!("tokenizers: {}", tc.names().join(", "));
            eprintln!("source: {} ({} bytes) -> {} blocks; concatenation {} the source", mem.display(), md.len(), proposal.len(), if proposal.iter().map(|(_, t)| t.as_str()).collect::<String>() == md { "reproduces" } else { "DOES NOT reproduce" });
            let _ = total;
            if args[0] == "propose" {
                let m = Manifest { version: 1, entries: proposal.iter().map(|(e, _)| e.clone()).collect() };
                println!("{}", serde_json::to_string_pretty(&m)?);
                for (e, t) in &proposal {
                    eprintln!("--- {} [{} tokens{}] {}\n{}", e.hash, e.tokens, e.split_part.as_deref().map(|s| format!(", part {s}")).unwrap_or_default(), e.heading, t.trim_end());
                }
            } else {
                let m = hashmem::commit(&paths, &proposal)?;
                m.validate(Some(&paths.blocks))?;
                println!("committed {} entries to {}", m.entries.len(), paths.manifest.display());
            }
        }
        Some("validate") => {
            let m = Manifest::load(&paths.manifest)?;
            m.validate(Some(&paths.blocks))?;
            let mut worst = 0;
            for e in &m.entries {
                let t = std::fs::read_to_string(hashmem::manifest::block_path(&paths.blocks, e))?;
                let n = tc.count(&t);
                worst = worst.max(n);
                if n > hashmem::MAX_BLOCK_TOKENS {
                    bail!("block {} has {n} tokens (> {})", e.hash, hashmem::MAX_BLOCK_TOKENS);
                }
            }
            println!("manifest OK: {} entries, every block hash resolves, largest block {worst} tokens (limit {})", m.entries.len(), hashmem::MAX_BLOCK_TOKENS);
        }
        Some("load") => {
            let q = args.iter().skip(1).filter(|a| *a != "--deep").cloned().collect::<Vec<_>>().join(" ");
            let depth = if args.iter().any(|a| a == "--deep") { Depth::Deep } else { Depth::Quick };
            let l = hashmem::load_context(&paths, &q, depth, &tc, &today)?;
            eprintln!("{} tokens (cap {}), kept {}, evicted {:?}", l.selection.tokens, depth.cap(), l.selection.kept.len(), l.selection.evicted);
            println!("{}", l.text);
        }
        Some("archive") => {
            let moved = hashmem::manifest::archive_stale(&paths.manifest, &paths.blocks, chrono::Local::now().date_naive(), 90)?;
            println!("archived {} block(s): {:?}", moved.len(), moved);
        }
        _ => bail!("usage: hashmem propose|commit|validate|load <query> [--deep]|archive"),
    }
    Ok(())
}
