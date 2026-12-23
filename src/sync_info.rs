//! Where `bedrock-cloud` keeps what it knows about a vault: outside of the vault, per device.

use std::path::{Path, PathBuf};

/// The folder for the sync files of a vault.
pub fn vault_dir(vault_root: &Path) -> Option<PathBuf> {
    let base = match std::env::var_os("BEDROCK_CLOUD_HOME").filter(|home| !home.is_empty()) {
        Some(home) => PathBuf::from(home),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("BedRock").join("cloud"),
    };
    // The same folder written in another way is the same vault.
    let full = vault_root.canonicalize().unwrap_or_else(|_| vault_root.to_path_buf());
    let text = full.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase();
    let hash = text.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
    });
    let name: String = full.file_name().unwrap_or_default().to_string_lossy().chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(30)
        .collect();
    Some(base.join(format!("{name}-{hash:016x}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_vault_has_its_own_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (a, b) = (dir.path().join("My Vault"), dir.path().join("b"));
        std::fs::create_dir_all(&a).expect("a");
        std::fs::create_dir_all(&b).expect("b");
        let place = |path: &Path| vault_dir(path).expect("dir");
        assert_ne!(place(&a), place(&b));
        assert_eq!(place(&a), place(&dir.path().join("b").join("..").join("my vault")));
        assert!(place(&a).file_name().is_some_and(|name| name.to_string_lossy().starts_with("MyVault-")));
        assert!(!place(&a).starts_with(&a));
    }
}
