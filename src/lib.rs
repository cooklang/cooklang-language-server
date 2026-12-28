//! Editor support for Cooklang.
//!
//! The rules, [`highlight`] and [`suggest`], are plain Rust over a text: no LSP,
//! no disk. The `server` feature (on by default) puts the language server on
//! them, `ffi` the Swift and Kotlin bindings.

mod aisle;
pub mod components;
pub mod highlight;
pub mod suggest;

#[cfg(feature = "ffi")]
mod ffi;

#[cfg(feature = "server")]
mod backend;
#[cfg(feature = "server")]
mod completion;
#[cfg(feature = "server")]
mod diagnostics;
#[cfg(feature = "server")]
mod document;
#[cfg(feature = "server")]
mod hover;
#[cfg(feature = "server")]
pub mod lsp;
#[cfg(feature = "server")]
mod semantic_tokens;
#[cfg(feature = "server")]
mod state;
#[cfg(feature = "server")]
mod symbols;
#[cfg(feature = "server")]
pub mod utils;

#[cfg(feature = "server")]
pub use backend::Backend;
#[cfg(feature = "server")]
pub use document::Document;
#[cfg(feature = "server")]
pub use lsp::LineEndings;
#[cfg(feature = "server")]
pub use state::ServerState;

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();

/// What a text is: a meal plan reads a little differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum DocumentKind {
    /// A `.cook` file.
    Recipe,
    /// A `.menu` file.
    Menu,
}
