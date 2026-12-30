//! Cmdloom: local-first, context-aware command suggestions for Zsh.

pub mod cli;
pub mod commands;
pub mod config;
pub mod context;
pub mod history;
pub mod project;
pub mod ranking;
pub mod safety;
pub mod shell;

/// Crate-wide result type. Errors are boxed so small modules can use `?` freely.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
