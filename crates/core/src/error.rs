use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("unsupported engine: {0}")]
    UnsupportedEngine(String),

    #[error("config error: {0}")]
    Config(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("process error: {0}")]
    Process(String),

    #[error("network error: {0}")]
    Network(String),

    #[error("job cancelled")]
    Cancelled,

    #[error("internal error: {0}")]
    Internal(String),
}

impl CoreError {
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::Validation(_) => "validation_error",
            CoreError::NotFound(_) => "not_found",
            CoreError::UnsupportedEngine(_) => "unsupported_engine",
            CoreError::Config(_) => "config_error",
            CoreError::Io(_) => "io_error",
            CoreError::Storage(_) => "storage_error",
            CoreError::Process(_) => "process_error",
            CoreError::Network(_) => "network_error",
            CoreError::Cancelled => "cancelled",
            CoreError::Internal(_) => "internal_error",
        }
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
