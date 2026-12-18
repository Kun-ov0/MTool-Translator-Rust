//! mtool-app — 用例编排层：配置持久化、翻译任务调度、进度事件与取消控制。

pub mod config;
pub mod runner;

pub use config::{encode_secret, decode_secret, relevant_glossary, AppConfig};
pub use runner::{
    spawn_job, spawn_job_with, FinishSummary, JobControl, JobEvent, JobOptions, LogLevel,
    ProgressSnapshot, TranslatorFactory,
};