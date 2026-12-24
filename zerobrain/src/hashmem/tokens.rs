//! Real token counts from the local models' `tokenizer.json` files. A text's count is the
//! LARGEST count across the loaded tokenizers, so a block that fits one model fits all of them.

use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};

pub trait TokenCount: Send + Sync {
    fn count(&self, text: &str) -> usize;
}

pub struct HfTokens {
    toks: Vec<(String, tokenizers::Tokenizer)>,
}

/// Where the tokenizers live when `ZB_TOKENIZERS` is not set (WSL view of D:\models, then Windows).
pub const DEFAULT_DIRS: &[&str] = &["/mnt/d/models/tokenizers", "D:\\models\\tokenizers", "D:/models/tokenizers"];
pub const MODELS: &[&str] = &["qwen2.5-1.5b-instruct", "lfm3-1.7b"];

impl HfTokens {
    pub fn from_files(paths: &[PathBuf]) -> Result<HfTokens> {
        if paths.is_empty() {
            bail!("no tokenizer.json files given");
        }
        let mut toks = Vec::new();
        for p in paths {
            let t = tokenizers::Tokenizer::from_file(p).map_err(|e| anyhow!("loading {}: {e}", p.display()))?;
            toks.push((p.display().to_string(), t));
        }
        Ok(HfTokens { toks })
    }

    /// `ZB_TOKENIZERS` (comma-separated tokenizer.json paths), else both models under the default dirs.
    /// Fails loudly when none are found: counts are never approximated.
    pub fn from_env() -> Result<HfTokens> {
        if let Ok(v) = std::env::var("ZB_TOKENIZERS") {
            let paths: Vec<PathBuf> = v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect();
            return HfTokens::from_files(&paths).context("ZB_TOKENIZERS");
        }
        for d in DEFAULT_DIRS {
            let paths: Vec<PathBuf> = MODELS.iter().map(|m| Path::new(d).join(m).join("tokenizer.json")).collect();
            if paths.iter().all(|p| p.is_file()) {
                return HfTokens::from_files(&paths);
            }
        }
        bail!("no tokenizer.json found: set ZB_TOKENIZERS or put the models' tokenizers under D:\\models\\tokenizers")
    }

    pub fn names(&self) -> Vec<String> {
        self.toks.iter().map(|(n, _)| n.clone()).collect()
    }
}

impl TokenCount for HfTokens {
    fn count(&self, text: &str) -> usize {
        self.toks.iter().map(|(_, t)| t.encode(text, false).map(|e| e.len()).unwrap_or(usize::MAX)).max().unwrap_or(0)
    }
}

/// Whitespace word counter, for unit tests of the algorithms only (never used for real budgets).
pub struct Words;
impl TokenCount for Words {
    fn count(&self, text: &str) -> usize {
        text.split_whitespace().count()
    }
}
