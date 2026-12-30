pub mod base64_image;
pub mod base64_text;
pub mod gzip;
pub mod html;
pub mod jwt;
pub mod url;

fn encode_text(text: &str, encoding: i32) -> Result<Vec<u8>, super::Issue> {
    if encoding == 3 && text.starts_with(['\u{feff}', '\u{fffe}']) {
        return Ok(std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect());
    }
    super::encode(text, encoding)
}
