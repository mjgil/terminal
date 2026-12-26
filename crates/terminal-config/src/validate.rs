// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Strict structural validation for `layouts.toml` (LAY-11/LAY-12).
//!
//! The full rule set is implemented by the layout-validation task; this
//! scaffold checks only the file version and non-empty layout ids.

use crate::error::LayoutError;
use crate::schema::LayoutsFile;
use crate::SCHEMA_VERSION;

/// Validate a parsed `layouts.toml` document before any pane is spawned.
pub fn validate_layouts(file: &LayoutsFile) -> Result<(), LayoutError> {
    if file.version <= 0 {
        return Err(LayoutError::Schema {
            path: "version".to_string(),
            message: "missing or non-positive schema version".to_string(),
        });
    }
    if file.version > SCHEMA_VERSION {
        return Err(LayoutError::Schema {
            path: "version".to_string(),
            message: format!(
                "written by a newer terminal (supported: {SCHEMA_VERSION}, found: {})",
                file.version
            ),
        });
    }
    let mut seen = std::collections::BTreeSet::new();
    for layout in &file.layouts {
        if layout.id.trim().is_empty() {
            return Err(LayoutError::Invalid {
                layout: None,
                message: "layout id must not be empty".to_string(),
            });
        }
        if !seen.insert(layout.id.clone()) {
            return Err(LayoutError::Invalid {
                layout: Some(layout.id.clone()),
                message: "duplicate layout id".to_string(),
            });
        }
    }
    Ok(())
}
