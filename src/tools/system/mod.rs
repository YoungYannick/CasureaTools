mod window_info;

use crate::AppWindow;

pub(super) fn install(app: &AppWindow) {
    window_info::install(app);
}
