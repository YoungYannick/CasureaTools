use crate::services::config::Window;

const TITLE_WIDTH_LOGICAL: f64 = 96.0;
const TITLE_HEIGHT_LOGICAL: f64 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Current {
    /// 窗口内容区的宽高，单位为逻辑像素
    pub width: u32,
    pub height: u32,
    /// 窗口外框左上角在桌面上的物理像素坐标
    pub x: i32,
    pub y: i32,
    pub maximized: bool,
    pub minimized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Monitor {
    /// 显示器在桌面上的位置和尺寸，单位为物理像素
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub primary: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placement {
    pub width: u32,
    pub height: u32,
    /// 窗口外框左上角在桌面上的物理像素坐标
    pub position: Option<(i32, i32)>,
    pub maximized: bool,
}

/// 最小化时忽略不可靠的坐标，最大化时只更新状态，保留普通窗口的位置和尺寸
pub(super) fn merge(saved: &Window, current: Current) -> Option<Window> {
    if current.minimized {
        return None;
    }

    let mut next = saved.clone();
    if current.maximized {
        next.maximized = true;
    } else {
        next.width = current.width.clamp(Window::MIN_WIDTH, Window::MAX_SIZE);
        next.height = current.height.clamp(Window::MIN_HEIGHT, Window::MAX_SIZE);
        next.x = Some(current.x);
        next.y = Some(current.y);
        next.maximized = false;
    }
    Some(next)
}

pub(super) fn differs(left: &Window, right: &Window) -> bool {
    left.width != right.width
        || left.height != right.height
        || left.x != right.x
        || left.y != right.y
        || left.maximized != right.maximized
}

/// 恢复窗口时确保能在当前显示器上拖动标题栏
/// 物理坐标用于跨屏定位，逻辑尺寸随目标屏幕的缩放比例调整
pub(super) fn restore(saved: &Window, monitors: &[Monitor]) -> Placement {
    let width = saved.width.clamp(Window::MIN_WIDTH, Window::MAX_SIZE);
    let height = saved.height.clamp(Window::MIN_HEIGHT, Window::MAX_SIZE);
    let saved_position = saved.x.zip(saved.y);

    if monitors.is_empty() {
        return Placement {
            width,
            height,
            position: saved_position,
            maximized: saved.maximized,
        };
    }

    if let Some(position) = saved_position
        && monitors
            .iter()
            .any(|monitor| title_is_reachable(position, width, *monitor))
    {
        return Placement {
            width,
            height,
            position: Some(position),
            maximized: saved.maximized,
        };
    }

    let monitor = monitors
        .iter()
        .find(|monitor| monitor.primary)
        .or_else(|| monitors.first());
    let position = monitor.map(|monitor| center_with_reachable_title(width, height, *monitor));
    Placement {
        width,
        height,
        position,
        maximized: saved.maximized,
    }
}

fn scale(monitor: Monitor) -> f64 {
    if monitor.scale.is_finite() && monitor.scale > 0.0 {
        monitor.scale
    } else {
        1.0
    }
}

fn title_is_reachable((x, y): (i32, i32), width: u32, monitor: Monitor) -> bool {
    if monitor.width == 0 || monitor.height == 0 {
        return false;
    }
    let factor = scale(monitor);
    let left = i64::from(monitor.x);
    let top = i64::from(monitor.y);
    let right = left + i64::from(monitor.width);
    let bottom = top + i64::from(monitor.height);
    let window_left = i64::from(x);
    let window_top = i64::from(y);
    let window_right = window_left + (f64::from(width) * factor).round() as i64;
    let title_bottom = window_top + (TITLE_HEIGHT_LOGICAL * factor).ceil() as i64;
    let visible_width = window_right.min(right) - window_left.max(left);
    let needed_width = (TITLE_WIDTH_LOGICAL * factor).ceil() as i64;

    window_top >= top
        && title_bottom <= bottom
        && visible_width >= needed_width.min(i64::from(monitor.width))
}

fn center_with_reachable_title(width: u32, height: u32, monitor: Monitor) -> (i32, i32) {
    let factor = scale(monitor);
    let monitor_width = i64::from(monitor.width);
    let monitor_height = i64::from(monitor.height);
    let window_width = (f64::from(width) * factor).round() as i64;
    let window_height = (f64::from(height) * factor).round() as i64;
    let left = i64::from(monitor.x);
    let top = i64::from(monitor.y);
    let x = if window_width <= monitor_width {
        left + (monitor_width - window_width) / 2
    } else {
        left
    };
    let y = if window_height <= monitor_height {
        top + (monitor_height - window_height) / 2
    } else {
        top
    };
    (clamp_i32(x), clamp_i32(y))
}

fn clamp_i32(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> Window {
        Window {
            remember: true,
            width: 1280,
            height: 720,
            x: Some(-1800),
            y: Some(80),
            maximized: false,
        }
    }

    fn monitor(x: i32, y: i32, width: u32, height: u32, scale: f64, primary: bool) -> Monitor {
        Monitor {
            x,
            y,
            width,
            height,
            scale,
            primary,
        }
    }

    #[test]
    fn disconnected_display_falls_back_to_primary_and_centers_window() {
        let restored = restore(&saved(), &[monitor(0, 0, 1920, 1080, 1.0, true)]);
        assert_eq!(restored.position, Some((320, 180)));
        assert!(title_is_reachable(
            restored.position.unwrap(),
            restored.width,
            monitor(0, 0, 1920, 1080, 1.0, true)
        ));
    }

    #[test]
    fn reachable_title_bar_preserves_multi_monitor_position() {
        let screens = [
            monitor(0, 0, 1920, 1080, 1.0, true),
            monitor(-2560, 0, 2560, 1440, 1.5, false),
        ];
        let restored = restore(&saved(), &screens);
        assert_eq!(restored.position, Some((-1800, 80)));
        assert_eq!((restored.width, restored.height), (1280, 720));
    }

    #[test]
    fn fallback_centers_logical_size_using_destination_dpi_scale() {
        let mut offscreen = saved();
        offscreen.x = Some(50_000);
        offscreen.y = Some(50_000);
        let display = monitor(-1600, 40, 2560, 1440, 1.5, true);
        let restored = restore(&offscreen, &[display]);
        assert_eq!(restored.position, Some((-1280, 220)));
        assert_eq!((restored.width, restored.height), (1280, 720));
        assert!(title_is_reachable(
            restored.position.unwrap(),
            restored.width,
            display
        ));
    }

    #[test]
    fn maximize_and_minimize_keep_last_normal_geometry() {
        let original = saved();
        let maximized = merge(
            &original,
            Current {
                width: 1920,
                height: 1040,
                x: 0,
                y: 0,
                maximized: true,
                minimized: false,
            },
        )
        .unwrap();
        assert_eq!(maximized.width, original.width);
        assert_eq!(maximized.height, original.height);
        assert_eq!((maximized.x, maximized.y), (original.x, original.y));
        assert!(maximized.maximized);

        assert!(
            merge(
                &original,
                Current {
                    width: 300,
                    height: 200,
                    x: 0,
                    y: 0,
                    maximized: false,
                    minimized: true,
                }
            )
            .is_none()
        );
    }

    #[test]
    fn normal_geometry_is_saved_as_logical_size_and_physical_position() {
        let next = merge(
            &saved(),
            Current {
                width: 1100,
                height: 700,
                x: -1200,
                y: 45,
                maximized: false,
                minimized: false,
            },
        )
        .unwrap();
        assert_eq!((next.width, next.height), (1100, 700));
        assert_eq!((next.x, next.y), (Some(-1200), Some(45)));
        assert!(!next.maximized);
    }

    #[test]
    fn unchanged_geometry_is_not_persisted_again() {
        let current = saved();
        assert!(!differs(&current, &current.clone()));
        let mut resized = current.clone();
        resized.width += 1;
        assert!(differs(&current, &resized));
    }

    #[test]
    fn no_available_monitors_preserves_saved_position_without_guessing() {
        let restored = restore(&saved(), &[]);
        assert_eq!(restored.position, Some((-1800, 80)));
    }
}
