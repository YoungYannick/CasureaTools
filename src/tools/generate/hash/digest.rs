use crate::tools::Issue;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use md5::Md5;
use sha1::Sha1;
use sha2::{
    Sha256, Sha512,
    digest::{FixedOutput, Update},
};
use std::io::{self, Read};

pub const ALGORITHMS: [&str; 4] = ["MD5", "SHA-1", "SHA-256", "SHA-512"];
pub type Digests = [Vec<u8>; ALGORITHMS.len()];

trait Hasher {
    fn write(&mut self, bytes: &[u8]);
    fn finish(self: Box<Self>) -> Vec<u8>;
}

impl<T: FixedOutput> Hasher for T {
    fn write(&mut self, bytes: &[u8]) {
        Update::update(self, bytes);
    }
    fn finish(self: Box<Self>) -> Vec<u8> {
        self.finalize_fixed().to_vec()
    }
}

fn hashers(key: Option<&[u8]>) -> Result<[Box<dyn Hasher>; ALGORITHMS.len()], Issue> {
    // 空密钥仍按 HMAC 处理，只有关闭 HMAC 时才计算普通散列
    match key {
        Some(key) => Ok([
            Box::new(Hmac::<Md5>::new_from_slice(key).map_err(|_| Issue::new("hash.hmac"))?),
            Box::new(Hmac::<Sha1>::new_from_slice(key).map_err(|_| Issue::new("hash.hmac"))?),
            Box::new(Hmac::<Sha256>::new_from_slice(key).map_err(|_| Issue::new("hash.hmac"))?),
            Box::new(Hmac::<Sha512>::new_from_slice(key).map_err(|_| Issue::new("hash.hmac"))?),
        ]),
        None => Ok([
            Box::<Md5>::default(),
            Box::<Sha1>::default(),
            Box::<Sha256>::default(),
            Box::<Sha512>::default(),
        ]),
    }
}

// 对每份输入只读取一次，读取错误仅影响本项，取消则退出整批
pub fn compute(
    mut input: impl Read,
    key: Option<&[u8]>,
    mut check: impl FnMut() -> Result<(), Issue>,
) -> Result<Option<Digests>, Issue> {
    let mut states = hashers(key)?;
    let mut buf = vec![0; 128 * 1024];
    loop {
        check()?;
        match input.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                for state in &mut states {
                    state.write(&buf[..n]);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(states.map(|state| state.finish())))
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(2 * bytes.len());
    for b in bytes {
        let _ = write!(text, "{b:02x}");
    }
    text
}

pub fn check_value(expected: &str, algorithm: i32, base64: bool, actual: &str) -> &'static str {
    let expected = expected.trim();
    if expected.is_empty() {
        return "";
    }
    let Some(&size) = [16_usize, 20, 32, 64].get(algorithm as usize) else {
        return "hash.invalid";
    };
    let matches = if base64 {
        if expected.len() != size.div_ceil(3) * 4
            || !STANDARD.decode(expected).is_ok_and(|v| v.len() == size)
        {
            return "hash.invalid";
        }
        expected == actual
    } else {
        if expected.len() != size * 2 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return "hash.invalid";
        }
        expected.eq_ignore_ascii_case(actual)
    };
    if actual.is_empty() {
        ""
    } else if matches {
        "hash.matches"
    } else {
        "hash.differs"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_known_digests_and_hmac_vectors() {
        let plain = compute(&b"abc"[..], None, || Ok(()))
            .ok()
            .flatten()
            .unwrap();
        assert_eq!(hex(&plain[0]), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&plain[1]), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            hex(&plain[2]),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&plain[3]),
            concat!(
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
                "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
            )
        );
        let keyed = compute(
            &b"The quick brown fox jumps over the lazy dog"[..],
            Some(b"key"),
            || Ok(()),
        )
        .ok()
        .flatten()
        .unwrap();
        assert_eq!(hex(&keyed[0]), "80070713463e7749b90c2dc24911e275");
        assert_eq!(hex(&keyed[1]), "de7c9b85b8b78aa6bc8a7a36f70a90701c9db4d9");
        assert_eq!(
            hex(&keyed[2]),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert_eq!(
            hex(&keyed[3]),
            concat!(
                "b42af09057bac1e2d41708e48a902e09b5ff7f12ab428a4fe86653c73dd248fb",
                "82f948a549f7b791a5b41915ee4d1ec3935357e4e2317250d0372afa2ebeeb3a"
            )
        );
    }

    #[test]
    fn verifies_encoding_and_exact_length() {
        let hash = "900150983cd24fb0d6963f7d28e17f72";
        assert_eq!(
            check_value(&hash.to_uppercase(), 0, false, hash),
            "hash.matches"
        );
        assert_eq!(check_value(hash, 1, false, hash), "hash.invalid");
        assert_eq!(
            check_value("kAFQmDzST7DWlj99KOF/cg==", 0, true, "x"),
            "hash.differs"
        );
        assert_eq!(
            check_value("kAFQmDzST7DWlj99KOF/cg=", 0, true, "x"),
            "hash.invalid"
        );
    }
}
