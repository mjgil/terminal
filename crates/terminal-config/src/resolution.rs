// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Starting-location values and resolution (LAY-1..LAY-5).

use std::path::PathBuf;

use crate::error::LayoutError;

/// A parsed `start_location` value (see §4 of the layouts spec).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartLocation {
    /// Omitted or literal `inherit`: use the invoking/focused pane context.
    Inherit,
    /// Literal `home`: resolve `$HOME` at launch.
    Home,
    /// Leading `~` expands to `$HOME`; the remainder is literal.
    HomeRelative(String),
    /// Absolute path used as-is.
    Absolute(PathBuf),
    /// Relative path resolved against the invoking process cwd.
    Relative(PathBuf),
}

impl StartLocation {
    /// Parse a raw `start_location` string.
    ///
    /// LAY-4: remote `ssh://` locations are rejected in v1.
    pub fn parse(raw: &str) -> Result<Self, LayoutError> {
        if raw.starts_with("ssh://") {
            return Err(LayoutError::StartLocation {
                value: raw.to_string(),
                message: "remote starting locations are not supported in v1".to_string(),
            });
        }
        if raw.is_empty() || raw == "inherit" {
            return Ok(Self::Inherit);
        }
        if raw == "home" {
            return Ok(Self::Home);
        }
        if raw == "~" {
            return Ok(Self::Home);
        }
        if let Some(rest) = raw.strip_prefix("~/") {
            return Ok(Self::HomeRelative(rest.to_string()));
        }
        let path = PathBuf::from(raw);
        if path.is_absolute() {
            Ok(Self::Absolute(path))
        } else {
            Ok(Self::Relative(path))
        }
    }
}

/// Resolution context supplied by the caller (no shell invocation, LAY-1).
#[derive(Debug, Clone, Default)]
pub struct ResolveContext {
    /// Value of `$HOME`, if known.
    pub home: Option<PathBuf>,
    /// Invoking process cwd or focused pane cwd.
    pub inherit: Option<PathBuf>,
}

/// Resolve a starting location to a concrete path. Full fallback/warning
/// behavior is implemented by the LAY-2/LAY-3 launch tasks; this scaffold
/// resolves the literal expansion rules of LAY-1 only.
pub fn resolve(location: &StartLocation, context: &ResolveContext) -> Option<PathBuf> {
    match location {
        StartLocation::Inherit => context.inherit.clone().or_else(|| context.home.clone()),
        StartLocation::Home => context.home.clone(),
        StartLocation::HomeRelative(rest) => context.home.as_ref().map(|home| home.join(rest)),
        StartLocation::Absolute(path) | StartLocation::Relative(path) => Some(path.clone()),
    }
}
