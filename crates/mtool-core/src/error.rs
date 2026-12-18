//! 统一错误类型与错误分类。

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Auth,
    RateLimit,
    Timeout,
    Network,
    Api,
    Parse,
    Config,
    Cancelled,
    Other,
}

#[derive(Debug, Clone)]
pub struct EngineError {
    pub kind: ErrorKind,
    pub message: String,
}

impl EngineError {
    pub fn classify_err(err: reqwest::Error) -> Self {
        let kind = if err.is_timeout() {
            ErrorKind::Timeout
        } else if err.is_connect() || err.is_request() {
            ErrorKind::Network
        } else {
            ErrorKind::Other
        };
        Self::new(kind, err.to_string())
    }

    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn api(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Api, message)
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Auth, message)
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Config, message)
    }

    /// 根据错误文本构造带分类的 EngineError。
    pub fn from_message(message: &str) -> Self {
        Self::new(Self::classify(message), message.to_string())
    }

    /// 按状态码 / 错误文本粗分类，供重试策略使用。
    pub fn classify(message: &str) -> ErrorKind {
        let m = message.to_lowercase();
        if m.contains("401") || m.contains("403") || m.contains("unauthorized") || m.contains("invalid api key") || m.contains("invalid_api_key") || m.contains("授权") {
            ErrorKind::Auth
        } else if m.contains("429") || m.contains("rate limit") || m.contains("too many") || m.contains("限流") || m.contains("quota") {
            ErrorKind::RateLimit
        } else if m.contains("timeout") || m.contains("timed out") || m.contains("超时") {
            ErrorKind::Timeout
        } else if m.contains("connect") || m.contains("dns") || m.contains("resolve") || m.contains("network") {
            ErrorKind::Network
        } else {
            ErrorKind::Api
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for EngineError {}

impl ErrorKind {
    pub fn kind_name(&self) -> &'static str {
        match self {
            ErrorKind::Auth => "auth",
            ErrorKind::RateLimit => "rate_limit",
            ErrorKind::Timeout => "timeout",
            ErrorKind::Network => "network",
            ErrorKind::Api => "api",
            ErrorKind::Parse => "parse",
            ErrorKind::Config => "config",
            ErrorKind::Cancelled => "cancelled",
            ErrorKind::Other => "other",
        }
    }
}

pub type EngineResult<T> = Result<T, EngineError>;
