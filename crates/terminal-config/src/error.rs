// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Error enums for layout and profile configuration.

use std::fmt;
use std::path::PathBuf;

/// Errors from loading, validating, resolving or saving `layouts.toml`.
#[derive(Debug)]
pub enum LayoutError {
    /// The configuration file could not be read or written.
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O error message.
        message: String,
    },
    /// The file is not valid TOML.
    Parse {
        /// Parser message including line/column when available.
        message: String,
    },
    /// A field is unknown or has the wrong type; `path` is the TOML path.
    Schema {
        /// Dotted TOML path (e.g. `layout[dev].tabs[0].root.first.typo`).
        path: String,
        /// What is wrong with the value.
        message: String,
    },
    /// A layout failed structural validation (LAY-12).
    Invalid {
        /// Offending layout id, when known.
        layout: Option<String>,
        /// Human-readable reason.
        message: String,
    },
    /// A requested layout id was not found.
    NotFound {
        /// The requested id.
        id: String,
        /// Near-match suggestions.
        suggestions: Vec<String>,
    },
    /// A starting location is unsupported or unresolvable (LAY-3/LAY-4).
    StartLocation {
        /// The raw location value.
        value: String,
        /// Human-readable reason.
        message: String,
    },
    /// An existing file would be overwritten without `--force` (LAY-8).
    WouldOverwrite {
        /// Path that already exists.
        path: PathBuf,
    },
    /// The operation is not implemented in this scaffold yet.
    Unimplemented(&'static str),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Parse { message } => write!(f, "invalid TOML: {message}"),
            Self::Schema { path, message } => write!(f, "{path}: {message}"),
            Self::Invalid { layout, message } => match layout {
                Some(id) => write!(f, "layout `{id}`: {message}"),
                None => write!(f, "invalid layout: {message}"),
            },
            Self::NotFound { id, suggestions } => {
                write!(f, "layout `{id}` not found")?;
                if !suggestions.is_empty() {
                    write!(f, " (did you mean: {}?)", suggestions.join(", "))?;
                }
                Ok(())
            }
            Self::StartLocation { value, message } => {
                write!(f, "start_location `{value}`: {message}")
            }
            Self::WouldOverwrite { path } => {
                write!(
                    f,
                    "{} already exists; pass --force to overwrite",
                    path.display()
                )
            }
            Self::Unimplemented(what) => write!(f, "{what} is not implemented yet"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// Errors from loading `terminal.toml` profiles and defaults.
#[derive(Debug)]
pub enum ConfigError {
    /// The configuration file could not be read.
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O error message.
        message: String,
    },
    /// The file is not valid TOML.
    Parse {
        /// Parser message including line/column when available.
        message: String,
    },
    /// A field is unknown or has the wrong type; `path` is the TOML path.
    Schema {
        /// Dotted TOML path.
        path: String,
        /// What is wrong with the value.
        message: String,
    },
    /// A referenced profile does not exist; lists the available profiles.
    UnknownProfile {
        /// The referenced profile name.
        name: String,
        /// Profiles that do exist.
        available: Vec<String>,
    },
    /// The file was written by a newer terminal version.
    NewerVersion {
        /// The `version` value found in the file.
        found: i64,
        /// The newest version this build understands.
        supported: i64,
    },
    /// The operation is not implemented in this scaffold yet.
    Unimplemented(&'static str),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Parse { message } => write!(f, "invalid TOML: {message}"),
            Self::Schema { path, message } => write!(f, "{path}: {message}"),
            Self::UnknownProfile { name, available } => {
                write!(f, "unknown profile `{name}`")?;
                if !available.is_empty() {
                    write!(f, " (available: {})", available.join(", "))?;
                }
                Ok(())
            }
            Self::NewerVersion { found, supported } => write!(
                f,
                "config version {found} was written by a newer terminal (supported: {supported})"
            ),
            Self::Unimplemented(what) => write!(f, "{what} is not implemented yet"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<toml::de::Error> for LayoutError {
    fn from(error: toml::de::Error) -> Self {
        Self::Parse {
            message: error.to_string(),
        }
    }
}

impl From<toml::de::Error> for ConfigError {
    fn from(error: toml::de::Error) -> Self {
        Self::Parse {
            message: error.to_string(),
        }
    }
}
