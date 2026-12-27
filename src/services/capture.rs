use crate::platform::capture::{CaptureError, Display, Rect, validate};
use crate::platform::{self, RawCapture};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub struct Snapshot {
    bounds: Rect,
    buffer: SharedPixelBuffer<Rgba8Pixel>,
    displays: Vec<Display>,
}

impl Snapshot {
    pub fn from_raw(raw: RawCapture, displays: Vec<Display>) -> Result<Self, CaptureError> {
        validate(raw.bounds.width, raw.bounds.height, raw.pixels.len())?;
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(raw.bounds.width, raw.bounds.height);
        buffer.make_mut_bytes().copy_from_slice(&raw.pixels);
        Ok(Self {
            bounds: raw.bounds,
            buffer,
            displays,
        })
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn image(&self) -> Image {
        Image::from_rgba8(self.buffer.clone())
    }

    pub fn pixel(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        if !self.bounds.contains(x, y) {
            return None;
        }
        let local_x = (i64::from(x) - i64::from(self.bounds.x)) as usize;
        let local_y = (i64::from(y) - i64::from(self.bounds.y)) as usize;
        let offset = (local_y * self.bounds.width as usize + local_x) * 4;
        let pixel = self.buffer.as_bytes().get(offset..offset + 3)?;
        Some([pixel[0], pixel[1], pixel[2]])
    }

    pub fn display_index(&self, x: i32, y: i32) -> Option<usize> {
        self.displays
            .iter()
            .position(|display| display.bounds.contains(x, y))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    ColorPicker,
}

#[derive(Default)]
pub struct CaptureService {
    snapshot: Option<Snapshot>,
    active: Option<CaptureKind>,
}

impl CaptureService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self, kind: CaptureKind) -> Result<(), CaptureError> {
        let displays = platform::capture_displays()?;
        let raw = platform::capture_desktop()?;
        self.begin_with(kind, raw, displays)
    }

    pub fn begin_with(
        &mut self,
        kind: CaptureKind,
        raw: RawCapture,
        displays: Vec<Display>,
    ) -> Result<(), CaptureError> {
        if self.active.is_some() {
            return Err(CaptureError::Busy);
        }
        let snapshot = Snapshot::from_raw(raw, displays)?;
        self.snapshot = Some(snapshot);
        self.active = Some(kind);
        Ok(())
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    #[cfg(test)]
    pub fn active(&self) -> Option<CaptureKind> {
        self.active
    }

    pub fn release(&mut self) {
        self.snapshot = None;
        self.active = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::capture::Display;

    fn raw() -> RawCapture {
        let mut pixels = Vec::new();
        for y in 0..3u8 {
            for x in 0..4u8 {
                pixels.extend_from_slice(&[x * 10, y * 10, 100 + x, 255]);
            }
        }
        RawCapture {
            bounds: Rect {
                x: -2,
                y: 5,
                width: 4,
                height: 3,
            },
            pixels,
        }
    }

    fn displays() -> Vec<Display> {
        vec![
            Display {
                bounds: Rect {
                    x: -2,
                    y: 5,
                    width: 2,
                    height: 3,
                },
                primary: false,
                name: r"\\.\DISPLAY2".into(),
            },
            Display {
                bounds: Rect {
                    x: 0,
                    y: 5,
                    width: 2,
                    height: 3,
                },
                primary: true,
                name: r"\\.\DISPLAY1".into(),
            },
        ]
    }

    #[test]
    fn samples_pixels_with_virtual_origin() {
        let snapshot = Snapshot::from_raw(raw(), displays()).unwrap();
        assert_eq!(snapshot.pixel(-2, 5), Some([0, 0, 100]));
        assert_eq!(snapshot.pixel(-1, 6), Some([10, 10, 101]));
        assert_eq!(snapshot.pixel(1, 7), Some([30, 20, 103]));
        assert_eq!(snapshot.pixel(2, 5), None);
        assert_eq!(snapshot.display_index(-1, 5), Some(0));
        assert_eq!(snapshot.display_index(1, 5), Some(1));
    }

    #[test]
    fn service_keeps_single_snapshot_until_released() {
        let mut service = CaptureService::new();
        service
            .begin_with(CaptureKind::ColorPicker, raw(), displays())
            .unwrap();
        assert_eq!(service.active(), Some(CaptureKind::ColorPicker));
        assert_eq!(
            service
                .begin_with(CaptureKind::ColorPicker, raw(), displays())
                .err(),
            Some(CaptureError::Busy)
        );
        assert!(service.snapshot().is_some());
        service.release();
        assert!(service.snapshot().is_none());
        assert_eq!(service.active(), None);
        service
            .begin_with(CaptureKind::ColorPicker, raw(), displays())
            .unwrap();
        assert_eq!(service.active(), Some(CaptureKind::ColorPicker));
    }
}
