// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Atomic `layouts.toml` save (LAY-7: temp file in the same directory, fsync,
//! rename, mode 0600). The atomic write is implemented by the layout-save
//! task; this scaffold exposes the entry point with the final signature.

use std::path::Path;

use crate::error::LayoutError;
use crate::schema::LayoutsFile;

/// Write `layouts.toml` atomically to `path`.
pub fn save_layouts(_path: &Path, _file: &LayoutsFile) -> Result<(), LayoutError> {
    Err(LayoutError::Unimplemented("atomic layouts.toml save"))
}
