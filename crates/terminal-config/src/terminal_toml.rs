// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! `terminal.toml` v1 loader, built-in `default` profile, defaults and
//! validation (task 31; §5.1 of `docs/spec-layouts-and-profiles.md`).
//!
//! Profiles are validated strictly: unknown keys are rejected with a TOML
//! parse location, numeric fields must be in range, and error messages never
//! quote profile values (no secrets in logs/errors).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::ConfigError;
use crate::layouts::{default_terminal_config_path, resolve_start, ResolvedStart};
use crate::profiles::Profile;
use crate::resolution::{ResolveContext, StartLocation};
use crate::schema::TerminalFile;
use crate::SCHEMA_VERSION;

/// Built-in `default` profile (spec §5.1 defaults).
pub fn builtin_default_profile() -> Profile {
    Profile::default()
}

/// Parse `terminal.toml` strictly and validate every profile.
pub fn parse_terminal_config(text: &str) -> Result<TerminalFile, ConfigError> {
    let file: TerminalFile = toml::from_str(text).map_err(config_parse_error)?;
    validate_terminal_config(&file)?;
    Ok(file)
}

fn config_parse_error(error: toml::de::Error) -> ConfigError {
    let message = match error.span() {
        Some(range) => format!("{error} (byte offset {})", range.start),
        None => error.to_string(),
    };
    ConfigError::Parse { message }
}

/// Structural validation of `terminal.toml`.
pub fn validate_terminal_config(file: &TerminalFile) -> Result<(), ConfigError> {
    if file.version <= 0 {
        return Err(ConfigError::Schema {
            path: "version".to_string(),
            message: "missing or non-positive schema version".to_string(),
        });
    }
    if file.version > SCHEMA_VERSION {
        return Err(ConfigError::NewerVersion {
            found: file.version,
            supported: SCHEMA_VERSION,
        });
    }
    for (name, profile) in &file.profiles {
        let path = format!("profiles.{name}");
        if name.trim().is_empty() {
            return Err(ConfigError::Schema {
                path: "profiles".to_string(),
                message: "profile name must not be empty".to_string(),
            });
        }
        if !profile.font_size.is_finite() || profile.font_size <= 0.0 {
            return Err(ConfigError::Schema {
                path: format!("{path}.font_size"),
                message: "font_size must be a finite number greater than 0".to_string(),
            });
        }
        if profile.theme.trim().is_empty() {
            return Err(ConfigError::Schema {
                path: format!("{path}.theme"),
                message: "theme must not be empty".to_string(),
            });
        }
        if profile.scrollback_lines == 0 && profile.scrollback_max_bytes == 0 {
            return Err(ConfigError::Schema {
                path: format!("{path}.scrollback_lines"),
                message: "scrollback_lines and scrollback_max_bytes cannot both be 0".to_string(),
            });
        }
        if let Some(location) = &profile.start_location {
            // Reject remote locations early (LAY-4) without echoing values in
            // the message.
            if StartLocation::parse(location).is_err() {
                return Err(ConfigError::Schema {
                    path: format!("{path}.start_location"),
                    message: "remote (ssh://) starting locations are not supported in v1"
                        .to_string(),
                });
            }
        }
        if let Some(shell) = &profile.shell {
            if shell.starts_with('$') {
                return Err(ConfigError::Schema {
                    path: format!("{path}.shell"),
                    message: "shell is literal and not expanded; omit it to use $SHELL".to_string(),
                });
            }
        }
    }
    Ok(())
}

/// Loaded profile set with the implicit `default` profile.
#[derive(Debug, Clone)]
pub struct ProfileSet {
    profiles: BTreeMap<String, Profile>,
    /// Path the file was loaded from (`None` for the built-in defaults).
    pub source: Option<PathBuf>,
}

impl Default for ProfileSet {
    fn default() -> Self {
        Self::builtin()
    }
}

impl ProfileSet {
    /// Built-in set: only the `default` profile with §5.1 defaults.
    pub fn builtin() -> Self {
        let mut profiles = BTreeMap::new();
        profiles.insert("default".to_string(), builtin_default_profile());
        Self {
            profiles,
            source: None,
        }
    }

    /// Build a set from a parsed document (keeps `default`).
    pub fn from_file(file: TerminalFile, source: Option<PathBuf>) -> Self {
        let mut profiles = file.profiles;
        profiles
            .entry("default".to_string())
            .or_insert_with(builtin_default_profile);
        Self { profiles, source }
    }

    /// Names of available profiles (sorted, includes `default`).
    pub fn names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }

    /// Resolve a profile by name; unknown names list the available ones.
    pub fn get(&self, name: &str) -> Result<&Profile, ConfigError> {
        self.profiles
            .get(name)
            .ok_or_else(|| ConfigError::UnknownProfile {
                name: name.to_string(),
                available: self.names(),
            })
    }
}

/// Load `terminal.toml` from `path`: a missing file yields the built-in
/// defaults; an invalid file is an error.
pub fn load_terminal_config(path: &Path) -> Result<ProfileSet, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let file = parse_terminal_config(&text)?;
            Ok(ProfileSet::from_file(file, Some(path.to_path_buf())))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(ProfileSet::builtin()),
        Err(error) => Err(ConfigError::Io {
            path: path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}

/// Load `terminal.toml` from the per-OS default location.
pub fn load_default_terminal_config() -> Result<ProfileSet, ConfigError> {
    load_terminal_config(&default_terminal_config_path())
}

/// Resolve a pane's starting location with precedence explicit pane >
/// profile > inherit (§4): `explicit` is the pane/layout `start_location`,
/// `profile` the resolved `Profile`, and `context` carries `$HOME` and the
/// inherited cwd.
pub fn resolve_pane_start(
    explicit: Option<&str>,
    profile: &Profile,
    context: &ResolveContext,
) -> Result<ResolvedStart, crate::LayoutError> {
    let raw = explicit
        .or(profile.start_location.as_deref())
        .unwrap_or("inherit");
    resolve_start(raw, context)
}
