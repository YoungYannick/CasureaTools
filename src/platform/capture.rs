// 屏幕捕获的纯数据模型与边界校验，不依赖具体平台 API
pub const MAX_DIMENSION: u32 = 32_768;
pub const MAX_PIXELS: u64 = 40_000_000;
pub const MAX_BYTES: u64 = MAX_PIXELS * 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    pub fn bottom(&self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let x = i64::from(x);
        let y = i64::from(y);
        x >= i64::from(self.x) && y >= i64::from(self.y) && x < self.right() && y < self.bottom()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    pub bounds: Rect,
    pub primary: bool,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureError {
    #[allow(dead_code)]
    Unsupported,
    Unavailable,
    TooLarge,
    Empty,
    Busy,
    Failed,
}

impl CaptureError {
    pub fn key(self) -> &'static str {
        match self {
            Self::Unsupported => "capture.unsupported",
            Self::Unavailable => "capture.unavailable",
            Self::TooLarge => "capture.too_large",
            Self::Empty => "capture.empty",
            Self::Busy => "capture.busy",
            Self::Failed => "capture.failed",
        }
    }
}

pub fn validate(width: u32, height: u32, bytes: usize) -> Result<(), CaptureError> {
    if width == 0 || height == 0 {
        return Err(CaptureError::Empty);
    }
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(CaptureError::TooLarge);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS {
        return Err(CaptureError::TooLarge);
    }
    let expected = pixels.checked_mul(4).ok_or(CaptureError::TooLarge)?;
    if expected > MAX_BYTES || bytes as u64 != expected {
        return Err(CaptureError::TooLarge);
    }
    Ok(())
}

// 逻辑坐标乘缩放后四舍五入到最近物理像素，负坐标同样按最近整数取整
pub fn round_physical(value: f32, scale: f32) -> i32 {
    if !value.is_finite() || !scale.is_finite() || scale <= 0.0 {
        return 0;
    }
    (value * scale).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_snapshot_dimensions_and_memory_budget() {
        assert_eq!(validate(1920, 1080, 1920 * 1080 * 4), Ok(()));
        assert_eq!(validate(0, 1080, 0), Err(CaptureError::Empty));
        assert_eq!(
            validate(MAX_DIMENSION + 1, 1, 0),
            Err(CaptureError::TooLarge)
        );
        assert_eq!(
            validate(8000, 8000, 8000 * 8000 * 4),
            Err(CaptureError::TooLarge)
        );
        assert_eq!(validate(10, 10, 399), Err(CaptureError::TooLarge));
    }

    #[test]
    fn rounds_logical_coordinates_and_checks_bounds() {
        assert_eq!(round_physical(10.4, 1.25), 13);
        assert_eq!(round_physical(10.6, 1.25), 13);
        assert_eq!(round_physical(-1.5, 1.0), -2);
        let bounds = Rect {
            x: -100,
            y: -50,
            width: 200,
            height: 100,
        };
        assert!(bounds.contains(-100, -50));
        assert!(bounds.contains(99, 49));
        assert!(!bounds.contains(100, 50));
        assert!(!bounds.contains(-101, -50));
    }
}
