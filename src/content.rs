use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

static CONTENT_ROOT: OnceLock<PathBuf> = OnceLock::new();

fn has_content_dirs(dir: &Path) -> bool {
    dir.join("guides").is_dir() && dir.join("data_sources").is_dir()
}

/// Resolves the runtime content root directory (`guides/`, `areas/`, `packets/`, `data_sources/`)
/// deterministically from explicit inputs so every fallback tier is unit-testable without
/// mutating global environment variables.
///
/// Priority:
/// 1. `CONTENT_DIR` environment override (when set and non-empty).
/// 2. Current working directory (`./`) if `guides/` and `data_sources/` exist there.
/// 3. `/app` if `/app/guides` and `/app/data_sources` exist (Docker/k3s runtime).
/// 4. Executable ancestor directories (up to 4 parents) if `guides/` and `data_sources/` exist.
/// 5. Compile-time `CARGO_MANIFEST_DIR` fallback (dev binaries and `cargo test` from any cwd).
pub fn resolve_content_root_from(
    env_override: Option<&str>,
    cwd: &Path,
    exe: Option<&Path>,
) -> PathBuf {
    if let Some(raw) = env_override.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(raw);
    }
    if has_content_dirs(cwd) {
        return cwd.to_path_buf();
    }
    let container_root = Path::new("/app");
    if has_content_dirs(container_root) {
        return container_root.to_path_buf();
    }
    if let Some(exe_path) = exe {
        for ancestor in exe_path.ancestors().skip(1).take(4) {
            if has_content_dirs(ancestor) {
                return ancestor.to_path_buf();
            }
        }
    }
    if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
        if !manifest_dir.trim().is_empty() {
            return PathBuf::from(manifest_dir);
        }
    }
    cwd.to_path_buf()
}

/// Returns the cached runtime content root directory.
pub fn content_root() -> &'static Path {
    CONTENT_ROOT
        .get_or_init(|| {
            let env_override = std::env::var("CONTENT_DIR").ok();
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let exe = std::env::current_exe().ok();
            resolve_content_root_from(env_override.as_deref(), &cwd, exe.as_deref())
        })
        .as_path()
}

fn validate_rel_path(rel_path: &str) -> Result<&Path, String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() {
        return Err("Content relative path must not be empty".to_string());
    }
    let path = Path::new(trimmed);
    for comp in path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!("Unsafe content relative path: '{rel_path}'"));
        }
    }
    Ok(path)
}

fn normalize_rel_path(root: &Path, full: &Path) -> Result<String, String> {
    let rel = full.strip_prefix(root).map_err(|e| {
        format!(
            "Failed to relativize {} against {}: {e}",
            full.display(),
            root.display()
        )
    })?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Ok(parts.join("/"))
}

fn collect_json_paths(
    dir: &Path,
    canon_root: &Path,
    depth: usize,
    acc: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > 16 {
        return Err(format!(
            "Content directory recursion limit exceeded at {}",
            dir.display()
        ));
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read content directory {}: {e}", dir.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("Failed to inspect entry in {}: {e}", dir.display()))?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let ft = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect file type in {}: {e}", dir.display()))?;
        let path = entry.path();
        if ft.is_symlink() {
            let canon = fs::canonicalize(&path).map_err(|e| {
                format!("Failed to resolve content symlink {}: {e}", path.display())
            })?;
            if !canon.starts_with(canon_root) {
                return Err(format!(
                    "Refusing symlink '{}' escaping content root",
                    path.display()
                ));
            }
            if canon.is_dir() {
                return Err(format!(
                    "Refusing directory symlink '{}' inside content tree",
                    path.display()
                ));
            }
            if canon.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                acc.push(canon);
            }
        } else if ft.is_dir() {
            collect_json_paths(&path, canon_root, depth + 1, acc)?;
        } else if ft.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            let canon = fs::canonicalize(&path).map_err(|e| {
                format!("Failed to resolve content file {}: {e}", path.display())
            })?;
            if !canon.starts_with(canon_root) {
                return Err(format!(
                    "Refusing content file '{}' outside content root",
                    path.display()
                ));
            }
            acc.push(canon);
        }
    }
    Ok(())
}

/// Reads a single UTF-8 content file relative to `root`.
pub fn read_content_file_from(root: &Path, rel_path: &str) -> Result<String, String> {
    let rel = validate_rel_path(rel_path)?;
    let canon_root = fs::canonicalize(root).map_err(|e| {
        format!(
            "Failed to resolve content root {} for '{}': {e}",
            root.display(),
            rel_path
        )
    })?;
    let full = root.join(rel);
    let canon_full = fs::canonicalize(&full).map_err(|e| {
        format!(
            "Failed to read content file '{}' (resolved to {}): {e}",
            rel_path,
            full.display()
        )
    })?;
    if !canon_full.starts_with(&canon_root) {
        return Err(format!(
            "Refusing content file '{}' outside content root (symlink escape)",
            rel_path
        ));
    }
    fs::read_to_string(&canon_full).map_err(|e| {
        format!(
            "Failed to read content file '{}' (resolved to {}): {e}",
            rel_path,
            canon_full.display()
        )
    })
}

/// Reads a single UTF-8 content file relative to [`content_root`].
pub fn read_content_file(rel_path: &str) -> Result<String, String> {
    read_content_file_from(content_root(), rel_path)
}

/// Recursively reads all `.json` files under `root/rel_dir`, sorted deterministically by
/// normalized forward-slash relative path from `root`.
pub fn read_content_dir_json_from(
    root: &Path,
    rel_dir: &str,
) -> Result<Vec<(String, String)>, String> {
    let rel = validate_rel_path(rel_dir)?;
    let canon_root = fs::canonicalize(root).map_err(|e| {
        format!(
            "Failed to resolve content root {} for '{}': {e}",
            root.display(),
            rel_dir
        )
    })?;
    let dir = root.join(rel);
    let canon_dir = fs::canonicalize(&dir).map_err(|e| {
        format!(
            "Content directory '{}' not found (resolved to {}): {e}",
            rel_dir,
            dir.display()
        )
    })?;
    if !canon_dir.starts_with(&canon_root) {
        return Err(format!(
            "Refusing content directory '{}' outside content root (symlink escape)",
            rel_dir
        ));
    }
    if !canon_dir.is_dir() {
        return Err(format!(
            "Content directory '{}' not found (resolved to {})",
            rel_dir,
            canon_dir.display()
        ));
    }
    let mut paths = Vec::new();
    collect_json_paths(&canon_dir, &canon_root, 0, &mut paths)?;

    let mut keyed: Vec<(String, PathBuf)> = Vec::with_capacity(paths.len());
    for path in paths {
        let norm = normalize_rel_path(&canon_root, &path)?;
        keyed.push((norm, path));
    }
    keyed.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::with_capacity(keyed.len());
    for (norm_path, full_path) in keyed {
        let raw = fs::read_to_string(&full_path).map_err(|e| {
            format!(
                "Failed to read content JSON '{}' (resolved to {}): {e}",
                norm_path,
                full_path.display()
            )
        })?;
        out.push((norm_path, raw));
    }
    Ok(out)
}

/// Recursively reads all `.json` files under `content_root()/rel_dir`, sorted deterministically
/// by normalized relative path.
pub fn read_content_dir_json(rel_dir: &str) -> Result<Vec<(String, String)>, String> {
    read_content_dir_json_from(content_root(), rel_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::uuid_v4;

    fn make_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jp-content-{label}-{}", uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_content_root_respects_priority_env_cwd_exe_and_manifest_fallback() {
        let empty_cwd = make_temp_dir("empty-cwd");
        let valid_cwd = make_temp_dir("valid-cwd");
        fs::create_dir_all(valid_cwd.join("guides")).unwrap();
        fs::create_dir_all(valid_cwd.join("data_sources")).unwrap();

        let exe_root = make_temp_dir("exe-root");
        fs::create_dir_all(exe_root.join("guides")).unwrap();
        fs::create_dir_all(exe_root.join("data_sources")).unwrap();
        let fake_exe = exe_root
            .join("target")
            .join("release")
            .join("japanhandbook-server");

        // 1. Explicit CONTENT_DIR wins over valid cwd and exe ancestor
        let from_env = resolve_content_root_from(
            Some("  /custom/japanhandbook-content  "),
            &valid_cwd,
            Some(&fake_exe),
        );
        assert_eq!(from_env, PathBuf::from("/custom/japanhandbook-content"));

        // Blank CONTENT_DIR is ignored
        let from_cwd_blank_env =
            resolve_content_root_from(Some("   "), &valid_cwd, Some(&fake_exe));
        assert_eq!(from_cwd_blank_env, valid_cwd);

        // 2. Valid cwd wins over exe ancestor
        let from_cwd = resolve_content_root_from(None, &valid_cwd, Some(&fake_exe));
        assert_eq!(from_cwd, valid_cwd);

        // 3/4. Exe ancestor (3 parents up from target/release/bin) resolves when cwd lacks dirs
        let from_exe = resolve_content_root_from(None, &empty_cwd, Some(&fake_exe));
        if !has_content_dirs(Path::new("/app")) {
            assert_eq!(from_exe, exe_root);
        }

        // 5. Manifest dir fallback when cwd and exe have no content dirs
        let from_fallback = resolve_content_root_from(None, &empty_cwd, None);
        if !has_content_dirs(Path::new("/app")) {
            assert_eq!(from_fallback, PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        }

        let _ = fs::remove_dir_all(&empty_cwd);
        let _ = fs::remove_dir_all(&valid_cwd);
        let _ = fs::remove_dir_all(&exe_root);
    }

    #[test]
    fn runtime_content_loads_all_guides_areas_packets_and_data_sources_deterministically() {
        let guides = read_content_dir_json("guides").unwrap();
        assert!(
            guides.len() >= 94,
            "Expected at least 94 guide JSON files, got {}",
            guides.len()
        );
        assert!(
            guides.windows(2).all(|w| w[0].0 < w[1].0),
            "Guides must be sorted deterministically by normalized relative path"
        );

        let areas = read_content_dir_json("areas").unwrap();
        assert_eq!(areas.len(), 13, "Expected 13 area JSON files");
        assert!(areas.windows(2).all(|w| w[0].0 < w[1].0));

        let packets = read_content_dir_json("packets").unwrap();
        assert_eq!(packets.len(), 16, "Expected 16 packet JSON files");
        assert!(packets.windows(2).all(|w| w[0].0 < w[1].0));

        for rel in [
            "data_sources/calculator_rules.json",
            "data_sources/civic_deadlines.json",
            "data_sources/form_helper.json",
            "data_sources/loans_verified.json",
            "data_sources/local_query_glosses.json",
            "data_sources/mail_decoder.json",
            "data_sources/medicine_import_rules.json",
            "data_sources/upstream_watches.json",
        ] {
            let raw = read_content_file(rel).unwrap();
            let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
            assert!(parsed.is_object(), "{rel} should parse as a JSON object");
        }

        // Reject path traversal
        assert!(read_content_file("../Cargo.toml").is_err());
        assert!(read_content_dir_json("../guides").is_err());

        // Verify recursive deterministic sorting & dotfile exclusion in a temp tree
        let tmp = make_temp_dir("recursive-sort");
        fs::create_dir_all(tmp.join("sub").join("b")).unwrap();
        fs::create_dir_all(tmp.join("sub").join("a")).unwrap();
        fs::write(tmp.join("sub").join("b").join("z.json"), r#"{"id":"z"}"#).unwrap();
        fs::write(tmp.join("sub").join("a").join("m.json"), r#"{"id":"m"}"#).unwrap();
        fs::write(tmp.join("sub").join(".hidden.json"), r#"{"id":"skip"}"#).unwrap();
        fs::write(tmp.join("sub").join("notes.txt"), "ignore").unwrap();

        let loaded = read_content_dir_json_from(&tmp, "sub").unwrap();
        let keys: Vec<&str> = loaded.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, vec!["sub/a/m.json", "sub/b/z.json"]);
        let _ = fs::remove_dir_all(&tmp);
    }
}
