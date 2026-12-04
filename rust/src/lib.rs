//! Rust port of the inline-figure and marker engine in `scripts/render_readme.py`.
//!
//! `format` holds the number and date formatters, `markers` the block and inline replacement,
//! `figures` the values derived from `assets/stats.json`, and `render` ties them together.

pub mod figures;
pub mod format;
pub mod markers;
pub mod render;
