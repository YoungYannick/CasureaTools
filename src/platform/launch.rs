#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchError {
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported,
    Missing,
    Denied,
    Failed,
}

impl LaunchError {
    pub(crate) fn category(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Missing => "missing",
            Self::Denied => "denied",
            Self::Failed => "failed",
        }
    }
}
