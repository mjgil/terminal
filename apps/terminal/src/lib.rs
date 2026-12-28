// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Library surface of the `terminal` crate so integration tests can exercise
//! the bounded session manager and pane helpers directly.

pub mod a11y;
pub mod app;
pub mod arrange;
pub mod automation;
pub mod broadcast;
pub mod cache;
pub mod cli;
pub mod focus;
pub mod history_nav;
pub mod history_ui;
pub mod layout_cli;
pub mod layout_cli_args;
pub mod layout_launch;
pub mod lifecycle;
pub mod memory;
pub mod memory_gate;
pub mod memory_max;
pub mod osc_bind;
pub mod pane_render;
pub mod pane_tree;
pub mod pressure;
pub mod render_scratch;
pub mod resize;
pub mod save_layout_ui;
pub mod scrollback_paint;
pub mod scrollback_view;
pub mod selection;
pub mod session;
pub mod session_manager;
