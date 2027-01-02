pub(crate) mod quick_launch;
mod window_info;

use crate::{AppWindow, tools::Jobs};

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    window_info::install(app, jobs);
    quick_launch::install(app, jobs);
}
