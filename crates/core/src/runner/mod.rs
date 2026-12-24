pub mod custom_cli;
pub mod ffmpeg;
pub mod gallerydl;
pub mod streamlink;
pub mod ytdlp;

use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;

use crate::error::CoreResult;
use crate::profile::EffectiveJobConfig;
use crate::protocol::{CoreEventPayload, EngineKind, MediaFormatInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlSignal {
    Run,
    GracefulStop,
    ForceKill,
}

#[derive(Debug, Clone)]
pub struct InspectContext {
    pub url: String,
    pub config: EffectiveJobConfig,
    pub cookie_file: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct InspectMetadata {
    pub title: Option<String>,
    pub uploader: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_sec: Option<f64>,
    pub item_count: Option<u64>,
    pub formats: Vec<MediaFormatInfo>,
    pub warnings: Vec<String>,
}

pub type EventCallback = Arc<dyn Fn(CoreEventPayload) + Send + Sync>;

pub type CommandCallback = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Clone)]
pub struct RunnerContext {
    pub job_id: String,
    pub url: String,
    pub config: EffectiveJobConfig,
    pub cookie_file: Option<PathBuf>,
    pub archive_file: Option<PathBuf>,
    pub control_rx: watch::Receiver<ControlSignal>,
    pub emit: EventCallback,
    pub on_command: CommandCallback,
}

impl RunnerContext {
    pub fn emit_event(&self, payload: CoreEventPayload) {
        (self.emit)(payload);
    }

    pub fn record_command(&self, cmd: String) {
        (self.on_command)(cmd);
    }

    pub fn control_signal(&self) -> ControlSignal {
        *self.control_rx.borrow()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RunnerResult {
    pub saved_files: Vec<String>,
    pub skipped_count: u64,
    pub command_line: String,
    pub title: Option<String>,
    pub thumbnail_url: Option<String>,
    pub cancelled: bool,
    pub graceful_cancel: bool,
}

#[async_trait]
pub trait EngineRunner: Send + Sync {
    fn engine_kind(&self) -> EngineKind;

    async fn inspect(&self, ctx: &InspectContext) -> CoreResult<InspectMetadata>;

    async fn execute(&self, ctx: &RunnerContext) -> CoreResult<RunnerResult>;
}

pub fn runner_for(engine: EngineKind) -> Box<dyn EngineRunner> {
    match engine {
        EngineKind::YtDlp => Box::new(ytdlp::YtDlpRunner),
        EngineKind::GalleryDl => Box::new(gallerydl::GalleryDlRunner),
        EngineKind::CustomCli => Box::new(custom_cli::CustomCliRunner),
        EngineKind::Streamlink => Box::new(streamlink::StreamlinkRunner),
    }
}
