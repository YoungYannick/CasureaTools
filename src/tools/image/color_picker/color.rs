// 颜色选择器的纯颜色计算，固定使用 sRGB 八位通道且不处理 Alpha
pub const SV_SIZE: u32 = 256;
pub const HUE_SIZE: u32 = 360;

pub fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> [u8; 3] {
    let hue = if hue.is_finite() {
        hue.rem_euclid(360.0)
    } else {
        0.0
    };
    let saturation = if saturation.is_finite() {
        saturation.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let value = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let chroma = value * saturation;
    let segment = hue / 60.0;
    let second = chroma * (1.0 - (segment % 2.0 - 1.0).abs());
    let (red, green, blue) = match segment as u32 {
        0 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    let offset = value - chroma;
    let channel = |component: f32| ((component + offset) * 255.0).round().clamp(0.0, 255.0) as u8;
    [channel(red), channel(green), channel(blue)]
}

pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let [red, green, blue] = rgb.map(|channel| f32::from(channel) / 255.0);
    let maximum = red.max(green).max(blue);
    let minimum = red.min(green).min(blue);
    let delta = maximum - minimum;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if (maximum - red).abs() <= f32::EPSILON {
        60.0 * (((green - blue) / delta) % 6.0)
    } else if (maximum - green).abs() <= f32::EPSILON {
        60.0 * ((blue - red) / delta + 2.0)
    } else {
        60.0 * ((red - green) / delta + 4.0)
    };
    let saturation = if maximum <= f32::EPSILON {
        0.0
    } else {
        delta / maximum
    };
    (hue.rem_euclid(360.0), saturation, maximum)
}

pub fn parse_hex(text: &str) -> Result<[u8; 3], &'static str> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("color.hex_invalid");
    }
    let channel = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&digits[range], 16).map_err(|_| "color.hex_invalid")
    };
    Ok([channel(0..2)?, channel(2..4)?, channel(4..6)?])
}

pub fn format_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

pub fn format_rgb(rgb: [u8; 3]) -> String {
    format!("rgb({}, {}, {})", rgb[0], rgb[1], rgb[2])
}

pub fn format_int(rgb: [u8; 3]) -> String {
    format!("{}, {}, {}", rgb[0], rgb[1], rgb[2])
}

pub fn parse_channel(text: &str) -> Result<u8, &'static str> {
    let text = text.trim();
    if text.is_empty() || text.len() > 3 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("color.channel_invalid");
    }
    let value = text.parse::<u16>().map_err(|_| "color.channel_invalid")?;
    if value > 255 {
        return Err("color.channel_invalid");
    }
    Ok(value as u8)
}

pub fn sv_image(hue: f32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((SV_SIZE * SV_SIZE * 4) as usize);
    for y in 0..SV_SIZE {
        let value = 1.0 - y as f32 / (SV_SIZE - 1) as f32;
        for x in 0..SV_SIZE {
            let saturation = x as f32 / (SV_SIZE - 1) as f32;
            let [red, green, blue] = hsv_to_rgb(hue, saturation, value);
            pixels.extend_from_slice(&[red, green, blue, 255]);
        }
    }
    pixels
}

pub fn hue_image() -> Vec<u8> {
    let mut pixels = Vec::with_capacity((HUE_SIZE * 4) as usize);
    for y in 0..HUE_SIZE {
        let [red, green, blue] = hsv_to_rgb(y as f32, 1.0, 1.0);
        pixels.extend_from_slice(&[red, green, blue, 255]);
    }
    pixels
}

pub fn contrast(rgb: [u8; 3]) -> [u8; 3] {
    let linear = |channel: u8| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2]);
    if luminance > 0.179 {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_hsv_and_rgb() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), [255, 0, 0]);
        assert_eq!(hsv_to_rgb(120.0, 1.0, 1.0), [0, 255, 0]);
        assert_eq!(hsv_to_rgb(240.0, 1.0, 1.0), [0, 0, 255]);
        assert_eq!(hsv_to_rgb(360.0, 1.0, 1.0), [255, 0, 0]);
        assert_eq!(hsv_to_rgb(0.0, 0.0, 0.0), [0, 0, 0]);
        assert_eq!(hsv_to_rgb(0.0, 0.0, 1.0), [255, 255, 255]);
        let (hue, saturation, value) = rgb_to_hsv([40, 124, 155]);
        assert!((hue - 196.17).abs() < 0.1, "{hue}");
        assert!((saturation - 0.7419).abs() < 0.001, "{saturation}");
        assert!((value - 0.6078).abs() < 0.001, "{value}");
        assert_eq!(hsv_to_rgb(hue, saturation, value), [40, 124, 155]);
        assert_eq!(rgb_to_hsv([128, 128, 128]).1, 0.0);
        assert_eq!(rgb_to_hsv([0, 0, 0]).2, 0.0);
    }

    #[test]
    fn parses_and_formats_hex_and_channels() {
        assert_eq!(parse_hex("#287C9B"), Ok([40, 124, 155]));
        assert_eq!(parse_hex("287c9b"), Ok([40, 124, 155]));
        assert_eq!(parse_hex(" #287C9B "), Ok([40, 124, 155]));
        for invalid in [
            "", "#", "#287C9", "#287C9BB", "#GGGGGG", "287C9G", "#28 7C9",
        ] {
            assert_eq!(parse_hex(invalid), Err("color.hex_invalid"), "{invalid}");
        }
        assert_eq!(format_hex([40, 124, 155]), "#287C9B");
        assert_eq!(format_rgb([40, 124, 155]), "rgb(40, 124, 155)");
        assert_eq!(format_int([40, 124, 155]), "40, 124, 155");
        assert_eq!(parse_channel("0"), Ok(0));
        assert_eq!(parse_channel(" 255 "), Ok(255));
        for invalid in ["", "-1", "256", "1.5", "abc", "1000", "+5"] {
            assert_eq!(
                parse_channel(invalid),
                Err("color.channel_invalid"),
                "{invalid}"
            );
        }
    }

    #[test]
    fn generates_palette_images_and_contrast() {
        let sv = sv_image(0.0);
        assert_eq!(sv.len(), (SV_SIZE * SV_SIZE * 4) as usize);
        assert_eq!(&sv[0..4], &[255, 255, 255, 255]);
        let bottom_left = ((SV_SIZE - 1) * SV_SIZE * 4) as usize;
        assert_eq!(&sv[bottom_left..bottom_left + 4], &[0, 0, 0, 255]);
        assert_eq!(&sv[4..8], &[255, 254, 254, 255]);
        let hue = hue_image();
        assert_eq!(hue.len(), (HUE_SIZE * 4) as usize);
        assert_eq!(&hue[0..4], &[255, 0, 0, 255]);
        assert_eq!(&hue[120 * 4..120 * 4 + 4], &[0, 255, 0, 255]);
        assert_eq!(contrast([255, 255, 255]), [0, 0, 0]);
        assert_eq!(contrast([0, 0, 0]), [255, 255, 255]);
        assert_eq!(contrast([40, 124, 155]), [255, 255, 255]);
    }
}
