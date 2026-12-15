pub mod pinyin;
pub mod system_info;

#[derive(Clone, Debug)]
pub(crate) struct LocalPort {
    pub address: std::net::SocketAddr,
    pub udp: bool,
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub started: Option<u64>,
    pub service: String,
    pub description: String,
}

impl LocalPort {
    pub fn can_terminate(&self) -> bool {
        self.pid > 4
            && self.pid != std::process::id()
            && self.started.is_some()
            && !self.path.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminateError {
    Changed,
    Denied,
    Failed,
}

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(crate) use windows::ports::{local_ports, terminate_owner};
#[cfg(windows)]
pub(crate) use windows::window::show_maximized;

#[cfg(not(windows))]
pub(crate) fn local_ports() -> Result<(Vec<LocalPort>, bool), ()> {
    Err(())
}

#[cfg(not(windows))]
pub(crate) fn terminate_owner(_: &LocalPort) -> Result<(), TerminateError> {
    Err(TerminateError::Denied)
}
