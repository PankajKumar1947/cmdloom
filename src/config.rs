//! Configuration and filesystem paths.
//!
//! Defaults follow the XDG base directory spec:
//! - data:   `$XDG_DATA_HOME/cmdloom` or `~/.local/share/cmdloom`
//! - config: `$XDG_CONFIG_HOME/cmdloom` or `~/.config/cmdloom`
//!
//! Setting `CMDLOOM_HOME` puts both files in one directory, which is handy for
//! tests and throwaway profiles.

use crate::Result;
use crate::safety;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_RETENTION_DAYS: u32 = 30;
pub const DEFAULT_RETENTION_EVENTS: u32 = 10_000;
pub const DEFAULT_ACCEPT_KEY: &str = "Right";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    /// Whether Cmdloom may show inline or shortlist suggestions.
    pub suggestions_enabled: bool,
    /// Whether lifecycle hooks should stop recording commands.
    pub collection_paused: bool,
    /// Events older than this are pruned after each recorded command.
    pub retention_days: u32,
    /// Maximum number of stored events; the oldest are pruned first.
    pub retention_events: u32,
    /// Directories (paths or wildcard patterns) where collection/suggestions are off.
    pub excluded_dirs: Vec<String>,
    /// Command patterns to exclude from collection and suggestions.
    pub excluded_patterns: Vec<String>,
    /// Zsh key name (documented for the ZLE widget; wired in the shell adapter).
    pub accept_key: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            suggestions_enabled: true,
            collection_paused: false,
            retention_days: DEFAULT_RETENTION_DAYS,
            retention_events: DEFAULT_RETENTION_EVENTS,
            excluded_dirs: Vec::new(),
            excluded_patterns: Vec::new(),
            accept_key: DEFAULT_ACCEPT_KEY.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub config_dir: PathBuf,
    pub db_file: PathBuf,
    pub config_file: PathBuf,
}

impl Paths {
    pub fn from_env() -> Self {
        if let Some(home) = env::var_os("CMDLOOM_HOME").filter(|value| !value.is_empty()) {
            let dir = PathBuf::from(home);
            return Self::from_dirs(dir.clone(), dir);
        }

        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let data_root = env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let config_root = env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));

        Self::from_dirs(data_root.join("cmdloom"), config_root.join("cmdloom"))
    }

    pub fn from_dirs(data_dir: PathBuf, config_dir: PathBuf) -> Self {
        Self {
            db_file: data_dir.join("history.db"),
            config_file: config_dir.join("config.json"),
            data_dir,
            config_dir,
        }
    }

    /// Create data/config directories with user-only (0700) permissions.
    pub fn ensure(&self) -> Result<()> {
        create_private_dir(&self.data_dir)?;
        create_private_dir(&self.config_dir)?;
        Ok(())
    }

    pub fn load_config(&self) -> Result<Config> {
        match fs::read(&self.config_file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_config(&self, config: &Config) -> Result<()> {
        self.ensure()?;
        let text = serde_json::to_string_pretty(config)?;
        write_private_file(&self.config_file, text.as_bytes())
    }
}

/// Whether `cwd` falls under one of the configured excluded directories.
pub fn is_dir_excluded(cwd: &Path, config: &Config) -> bool {
    if config.excluded_dirs.is_empty() {
        return false;
    }
    let cwd_text = cwd.to_string_lossy();
    config.excluded_dirs.iter().any(|entry| {
        let entry = entry.trim();
        if entry.is_empty() {
            return false;
        }
        let expanded = expand_tilde(entry);
        let candidate = Path::new(&expanded);
        if candidate.is_absolute() && (expanded.contains('*') || expanded.contains('?')) {
            safety::wildcard_match(&expanded, &cwd_text)
        } else if candidate.is_absolute() {
            let canonical = fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_path_buf());
            cwd.starts_with(&canonical) || cwd.starts_with(candidate)
        } else if entry.contains('*') || entry.contains('?') {
            safety::wildcard_match(entry, &cwd_text)
                || cwd.components().any(|component| {
                    safety::wildcard_match(entry, &component.as_os_str().to_string_lossy())
                })
        } else {
            cwd.components()
                .any(|component| component.as_os_str() == entry)
                || cwd_text.contains(&format!("/{entry}/"))
        }
    })
}

fn expand_tilde(value: &str) -> String {
    if value == "~" {
        return env::var("HOME").unwrap_or_else(|_| value.to_string());
    }
    if let Some(rest) = value.strip_prefix("~/")
        && let Ok(home) = env::var("HOME")
    {
        return Path::new(&home).join(rest).to_string_lossy().into_owned();
    }
    value.to_string()
}

fn create_private_dir(path: &Path) -> Result<()> {
    if !path.is_absolute() || path.parent().is_none() || path.is_symlink() {
        return Err("use a dedicated absolute directory for Cmdloom data".into());
    }
    if path.exists() {
        use std::os::unix::fs::MetadataExt;
        let dir = path.canonicalize()?;
        let meta = dir.metadata()?;
        let home = env::var_os("HOME").and_then(|v| fs::canonicalize(v).ok());
        if !meta.is_dir()
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o1000 != 0
            || home.as_ref() == Some(&dir)
            || dir.parent().is_none()
            || (dir == env::current_dir()? && meta.mode() & 0o777 != 0o700)
        {
            return Err("choose a dedicated private Cmdloom directory".into());
        }
        if meta.mode() & 0o777 == 0o700 {
            return Ok(());
        }
    }
    fs::create_dir_all(path)?;
    set_mode(path, 0o700)
}

/// Write a file that should only be readable by its owner (0600).
pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(bytes)?;
    fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_private_and_bounded() {
        let config = Config::default();
        assert!(config.suggestions_enabled);
        assert!(!config.collection_paused);
        assert_eq!(config.retention_days, 30);
        assert_eq!(config.retention_events, 10_000);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn config_round_trips_through_json() {
        let mut config = Config::default();
        config.suggestions_enabled = false;
        config.excluded_dirs = vec!["~/work/secret".to_string()];
        config.excluded_patterns = vec!["docker login*".to_string()];
        let text = serde_json::to_string(&config).unwrap();
        let parsed: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(config, parsed);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let parsed: Config = serde_json::from_str(r#"{"collection_paused": true}"#).unwrap();
        assert!(parsed.collection_paused);
        assert!(parsed.suggestions_enabled);
        assert_eq!(parsed.retention_events, 10_000);
    }

    #[test]
    fn wildcard_excluded_dirs_match_paths() {
        let config = Config {
            excluded_dirs: vec!["*secret*".to_string(), "node_modules".to_string()],
            ..Config::default()
        };
        assert!(is_dir_excluded(
            Path::new("/work/secret-project/src"),
            &config
        ));
        assert!(is_dir_excluded(
            Path::new("/work/app/node_modules/pkg"),
            &config
        ));
        assert!(!is_dir_excluded(Path::new("/work/app/src"), &config));
    }
}
