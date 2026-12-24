use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Which files the Fast Brain may read: inside configured roots, never secrets.
#[derive(Clone, Debug)]
pub struct PathPolicy {
    roots: Vec<PathBuf>,
}

const DENY_NAMES: &[&str] = &["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", ".netrc", ".npmrc", ".pypirc", "credentials", "shadow", "authorized_keys"];
const DENY_COMPONENTS: &[&str] = &[".ssh", ".aws", ".gnupg", ".kube", ".docker"];
const DENY_EXTS: &[&str] = &["pem", "key", "p12", "pfx"];

impl PathPolicy {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        PathPolicy { roots: roots.into_iter().filter_map(|r| r.canonicalize().ok()).collect() }
    }

    /// Resolve (symlinks, `..`) and authorise. Returns the canonical path.
    pub fn check(&self, p: &str) -> Result<PathBuf> {
        let canon = Path::new(p).canonicalize().map_err(|_| anyhow!("cannot read '{p}' (not found)"))?;
        if !self.roots.iter().any(|r| canon.starts_with(r)) {
            return Err(anyhow!("'{p}' is outside the allowed roots"));
        }
        if looks_secret(&canon) {
            return Err(anyhow!("'{p}' looks like a secret file; refusing"));
        }
        Ok(canon)
    }
}

/// Lexical check: does this path name a credential/secret file (.env*, ssh/cloud dirs, key files)?
pub fn looks_secret(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let bad_comp = p.components().any(|c| DENY_COMPONENTS.contains(&c.as_os_str().to_string_lossy().as_ref()));
    name.starts_with(".env") || DENY_NAMES.contains(&name.as_str()) || DENY_EXTS.contains(&ext.as_str()) || bad_comp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_secrets_traversal_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("r");
        std::fs::create_dir_all(root.join(".ssh")).unwrap();
        std::fs::write(root.join("ok.txt"), "x").unwrap();
        std::fs::write(root.join(".env"), "S=1").unwrap();
        std::fs::write(root.join(".env.local"), "S=1").unwrap();
        std::fs::write(root.join("server.PEM"), "x").unwrap();
        std::fs::write(root.join(".ssh/config"), "x").unwrap();
        std::fs::write(d.path().join("outside.txt"), "x").unwrap();
        std::os::unix::fs::symlink(d.path().join("outside.txt"), root.join("link.txt")).unwrap();
        let p = PathPolicy::new(vec![root.clone()]);
        assert!(p.check(root.join("ok.txt").to_str().unwrap()).is_ok());
        for bad in [".env", ".env.local", "server.PEM", ".ssh/config", "link.txt", "../outside.txt", "missing"] {
            assert!(p.check(root.join(bad).to_str().unwrap()).is_err(), "{bad} must be refused");
        }
    }
}
