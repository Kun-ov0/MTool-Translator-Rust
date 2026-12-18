//! mtool-core — 与界面无关的领域层：翻译引擎、文本扫描、占位符保护、缓存与配置模型。

pub mod batch;
pub mod cache;
pub mod document;
pub mod embed_skip;
pub mod engine;
pub mod error;
pub mod lang;
pub mod plugin;
pub mod pricing;
pub mod prompt;
pub mod quality;
pub mod refine;
pub mod semantic;
pub mod text;
pub mod update;
pub mod webhook;

pub use document::{DocumentSummary, Issue, MtoolDocument};
pub use engine::{create_translator, CacheStats, EngineConfig, EngineKind, Translator};
pub use error::{EngineError, EngineResult, ErrorKind};