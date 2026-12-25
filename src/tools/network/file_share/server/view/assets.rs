pub(in super::super) const STYLE: &str = include_str!("file-share.css");
pub(in super::super) const SCRIPT: &str = include_str!("file-share.js");

pub(in super::super) fn fingerprint(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
