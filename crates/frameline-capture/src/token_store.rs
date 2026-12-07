use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::CaptureError;

const APP_CACHE_DIR: &str = "frameline";
const TOKENS_SUBDIR: &str = "tokens";
const LEGACY_RESTORE_TOKEN_FILENAME: &str = "restore_token";
const DEFAULT_TOKEN_KEY: &str = "default";
const DISPLAY_TOKEN_PREFIX: &str = "display_";

/// Sanitizes a restore token key so it strictly contains `[A-Za-z0-9_-]` characters and can
/// never traverse outside the tokens directory.
pub fn sanitize_token_key(key: &str) -> Result<String, CaptureError> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(CaptureError::Parse(
            "restore token key cannot be empty".to_string(),
        ));
    }

    let sanitized: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(128)
        .collect();

    if sanitized.is_empty()
        || !sanitized
            .bytes()
            .any(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(CaptureError::Parse(format!(
            "restore token key {key:?} contains no valid characters"
        )));
    }

    Ok(sanitized)
}

/// Builds the canonical token key for a named display output (e.g. `"display_DP-1"`).
pub fn monitor_token_key(monitor_name: &str) -> String {
    format!("{DISPLAY_TOKEN_PREFIX}{}", monitor_name.trim())
}

pub(crate) fn resolve_cache_dir(xdg_cache_home: Option<&OsStr>, home: Option<&OsStr>) -> PathBuf {
    if let Some(xdg) = xdg_cache_home
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join(APP_CACHE_DIR);
    }

    if let Some(home_dir) = home
        && !home_dir.is_empty()
    {
        return PathBuf::from(home_dir).join(".cache").join(APP_CACHE_DIR);
    }

    std::env::temp_dir().join(APP_CACHE_DIR)
}

pub(crate) fn resolve_tokens_dir(xdg_cache_home: Option<&OsStr>, home: Option<&OsStr>) -> PathBuf {
    resolve_cache_dir(xdg_cache_home, home).join(TOKENS_SUBDIR)
}

pub(crate) fn resolve_token_path(xdg_cache_home: Option<&OsStr>, home: Option<&OsStr>) -> PathBuf {
    resolve_tokens_dir(xdg_cache_home, home).join(format!("{DEFAULT_TOKEN_KEY}.token"))
}

/// Returns the default directory for per-target keyed Wayland screencast restore tokens:
/// `$XDG_CACHE_HOME/frameline/tokens` or `$HOME/.cache/frameline/tokens`.
pub fn default_tokens_dir() -> PathBuf {
    let xdg = std::env::var_os("XDG_CACHE_HOME");
    let home = std::env::var_os("HOME");
    resolve_tokens_dir(xdg.as_deref(), home.as_deref())
}

/// Returns the default cache path for the `"default"` Wayland screencast portal restore token:
/// `$XDG_CACHE_HOME/frameline/tokens/default.token` or `$HOME/.cache/frameline/tokens/default.token`.
pub fn default_token_path() -> PathBuf {
    let xdg = std::env::var_os("XDG_CACHE_HOME");
    let home = std::env::var_os("HOME");
    resolve_token_path(xdg.as_deref(), home.as_deref())
}

/// Resolves `<tokens_dir>/<sanitized_key>.token`.
pub fn token_path_in_dir(tokens_dir: &Path, key: &str) -> Result<PathBuf, CaptureError> {
    let sanitized = sanitize_token_key(key)?;
    Ok(tokens_dir.join(format!("{sanitized}.token")))
}

/// Resolves `~/.cache/frameline/tokens/<sanitized_key>.token`.
pub fn token_path_for(key: &str) -> Result<PathBuf, CaptureError> {
    token_path_in_dir(&default_tokens_dir(), key)
}

/// Loads a persisted restore token from an explicit file path, trimming whitespace and returning
/// `None` if the file is missing, unreadable, or empty.
pub fn load_restore_token_from(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Loads a keyed restore token from `tokens_dir/<sanitized_key>.token`.
pub fn load_restore_token_in(tokens_dir: &Path, key: &str) -> Option<String> {
    let path = token_path_in_dir(tokens_dir, key).ok()?;
    load_restore_token_from(&path)
}

/// Loads a keyed restore token from `~/.cache/frameline/tokens/<sanitized_key>.token`.
pub fn load_restore_token_for(key: &str) -> Option<String> {
    load_restore_token_in(&default_tokens_dir(), key)
}

/// Loads the persisted Wayland screencast restore token under key `"default"`.
pub fn load_restore_token() -> Option<String> {
    load_restore_token_for(DEFAULT_TOKEN_KEY)
}

/// Persists `token` to an explicit file path, creating parent directories and restricting file
/// permissions to `0o600` on Unix.
pub fn save_restore_token_to(path: &Path, token: &str) -> Result<(), CaptureError> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(CaptureError::Parse(
            "cannot save an empty restore token".to_string(),
        ));
    }

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(trimmed.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }

    #[cfg(not(unix))]
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        file.write_all(trimmed.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }

    Ok(())
}

/// Persists `token` under `tokens_dir/<sanitized_key>.token` (mode `0o600` on Unix).
pub fn save_restore_token_in(tokens_dir: &Path, key: &str, token: &str) -> Result<(), CaptureError> {
    let path = token_path_in_dir(tokens_dir, key)?;
    save_restore_token_to(&path, token)
}

/// Persists `token` under `~/.cache/frameline/tokens/<sanitized_key>.token` (mode `0o600` on Unix).
pub fn save_restore_token_for(key: &str, token: &str) -> Result<(), CaptureError> {
    save_restore_token_in(&default_tokens_dir(), key, token)
}

/// Persists `token` under key `"default"`, creating parent directories and restricting file
/// permissions to `0o600` on Unix.
pub fn save_restore_token(token: &str) -> Result<(), CaptureError> {
    save_restore_token_for(DEFAULT_TOKEN_KEY, token)
}

/// Removes a keyed restore token file from `tokens_dir`. Succeeds if the file does not exist.
pub fn clear_restore_token_in(tokens_dir: &Path, key: &str) -> Result<(), CaptureError> {
    let path = token_path_in_dir(tokens_dir, key)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CaptureError::Io(err)),
    }
}

/// Removes `~/.cache/frameline/tokens/<sanitized_key>.token`. Succeeds if the file does not exist.
pub fn clear_restore_token_for(key: &str) -> Result<(), CaptureError> {
    clear_restore_token_in(&default_tokens_dir(), key)
}

/// Removes any legacy unkeyed `~/.cache/frameline/restore_token` file if present.
pub fn clear_legacy_restore_token() {
    let xdg = std::env::var_os("XDG_CACHE_HOME");
    let home = std::env::var_os("HOME");
    let legacy = resolve_cache_dir(xdg.as_deref(), home.as_deref()).join(LEGACY_RESTORE_TOKEN_FILENAME);
    let _ = fs::remove_file(legacy);
}

/// Lists all valid non-empty saved token keys inside `tokens_dir`, sorted alphabetically.
pub fn list_saved_token_keys_in(tokens_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(tokens_dir) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(OsStr::to_str) != Some("token") || !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
            continue;
        };
        if stem.is_empty()
            || !stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            continue;
        }
        if load_restore_token_from(&path).is_some() {
            keys.push(stem.to_owned());
        }
    }
    keys.sort();
    keys
}

/// Lists all valid non-empty saved token keys inside `~/.cache/frameline/tokens`, sorted alphabetically.
pub fn list_saved_token_keys() -> Vec<String> {
    list_saved_token_keys_in(&default_tokens_dir())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "frameline-token-store-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn resolves_xdg_and_home_fallback_paths() {
        let xdg = resolve_token_path(Some(OsStr::new("/tmp/xdg-cache")), Some(OsStr::new("/home/u")));
        assert_eq!(
            xdg,
            PathBuf::from("/tmp/xdg-cache/frameline/tokens/default.token")
        );

        let empty_xdg = resolve_token_path(Some(OsStr::new("")), Some(OsStr::new("/home/u")));
        assert_eq!(
            empty_xdg,
            PathBuf::from("/home/u/.cache/frameline/tokens/default.token")
        );

        let home_only = resolve_token_path(None, Some(OsStr::new("/home/u")));
        assert_eq!(
            home_only,
            PathBuf::from("/home/u/.cache/frameline/tokens/default.token")
        );

        let default_path = default_token_path();
        assert!(default_path.ends_with(Path::new("frameline/tokens/default.token")));
    }

    #[test]
    fn round_trips_token_in_temp_path_with_0600_mode() {
        let dir = unique_temp_dir("roundtrip");
        let path = dir.join("nested").join("frameline").join("tokens").join("default.token");

        assert_eq!(load_restore_token_from(&path), None);

        save_restore_token_to(&path, "  portal-token-abc-123 \n").unwrap();
        assert_eq!(
            load_restore_token_from(&path),
            Some("portal-token-abc-123".to_string())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);

            // Overwriting a pre-existing looser file must tighten permissions back to 0o600.
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            save_restore_token_to(&path, "portal-token-xyz-789").unwrap();
            let tightened = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(tightened, 0o600);
            assert_eq!(
                load_restore_token_from(&path),
                Some("portal-token-xyz-789".to_string())
            );
        }

        // Empty / whitespace-only files yield None, and saving empty tokens is rejected.
        fs::write(&path, "   \n\t  ").unwrap();
        assert_eq!(load_restore_token_from(&path), None);
        assert!(save_restore_token_to(&path, "   ").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keyed_tokens_isolate_monitors_sanitize_keys_and_clear_cleanly() {
        let dir = unique_temp_dir("keyed");
        let tokens_dir = dir.join("tokens");

        assert_eq!(sanitize_token_key("display_DP-1").unwrap(), "display_DP-1");
        assert_eq!(
            sanitize_token_key("display_HDMI-A-1").unwrap(),
            "display_HDMI-A-1"
        );
        assert_eq!(sanitize_token_key("DP-1.2/foo").unwrap(), "DP-1_2_foo");
        assert!(sanitize_token_key("").is_err());
        assert!(sanitize_token_key("   ").is_err());
        assert!(sanitize_token_key("../..").is_err());

        assert!(list_saved_token_keys_in(&tokens_dir).is_empty());

        save_restore_token_in(&tokens_dir, "display_DP-1", "tok-dp1-landscape").unwrap();
        save_restore_token_in(&tokens_dir, "display_HDMI-A-1", "tok-hdmi-portrait").unwrap();
        save_restore_token_in(&tokens_dir, "default", "tok-default").unwrap();

        assert_eq!(
            load_restore_token_in(&tokens_dir, "display_DP-1"),
            Some("tok-dp1-landscape".to_string())
        );
        assert_eq!(
            load_restore_token_in(&tokens_dir, "display_HDMI-A-1"),
            Some("tok-hdmi-portrait".to_string())
        );
        assert_eq!(load_restore_token_in(&tokens_dir, "display_DP-2"), None);

        assert_eq!(
            list_saved_token_keys_in(&tokens_dir),
            vec![
                "default".to_string(),
                "display_DP-1".to_string(),
                "display_HDMI-A-1".to_string(),
            ]
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dp1_path = token_path_in_dir(&tokens_dir, "display_DP-1").unwrap();
            let mode = fs::metadata(&dp1_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Clearing HDMI-A-1 must not touch DP-1 or default.
        clear_restore_token_in(&tokens_dir, "display_HDMI-A-1").unwrap();
        assert_eq!(load_restore_token_in(&tokens_dir, "display_HDMI-A-1"), None);
        assert_eq!(
            load_restore_token_in(&tokens_dir, "display_DP-1"),
            Some("tok-dp1-landscape".to_string())
        );
        // Clearing a non-existent key is idempotent.
        clear_restore_token_in(&tokens_dir, "display_HDMI-A-1").unwrap();

        assert_eq!(
            list_saved_token_keys_in(&tokens_dir),
            vec!["default".to_string(), "display_DP-1".to_string()]
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
