mod buffer;
mod handlers;
mod http;
mod network;
mod view;

#[cfg(test)]
mod tests;

pub use network::bind;
pub(super) use network::filter_endpoints;

use super::model::Endpoint;
use std::time::Duration;
use tokio::net::TcpListener;

#[derive(Debug, Clone, Copy)]
pub struct StartError {
    pub key: &'static str,
}

pub struct BoundServer {
    listeners: Vec<TcpListener>,
    buffers: buffer::StreamBufferPool,
    endpoints: Vec<Endpoint>,
    candidate_endpoints: Vec<Endpoint>,
    notice: Option<&'static str>,
    dual_stack: bool,
}

const HEADER_LIMIT: usize = 32 * 1024;
const TARGET_LIMIT: usize = 8192;
const BUFFER_SIZE: usize = 64 * 1024;
const STREAM_BUFFER_SIZE: usize = 512 * 1024;
const FILE_CHECK_INTERVAL: u64 = 4 * 1024 * 1024;
const TEXT_PREVIEW_LIMIT: u64 = 2 * 1024 * 1024;
const STREAM_BUFFER_POOL_LIMIT: usize = 32;
const UPLOAD_HEADER: &str = "x-casurea-upload";
const NO_PROGRESS_TIMEOUT: Duration = Duration::from_secs(60);
const HEADER_TIMEOUT: Duration = Duration::from_secs(15);
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECTION_QUEUE: usize = 128;
const CONNECTION_LIMIT: usize = 256;
const APP_MARK: &[u8] = include_bytes!("../../../../../assets/icons/app-mark.png");
const APP_ICON: &[u8] = include_bytes!("../../../../../assets/icons/app.ico");
