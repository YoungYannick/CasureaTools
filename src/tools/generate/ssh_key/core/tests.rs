use super::*;
use ssh_key::{HashAlg, PublicKey};
use std::{cell::Cell, process::Command};

const ALGORITHMS: [Algorithm; 7] = [
    Algorithm::Ed25519,
    Algorithm::Ecdsa256,
    Algorithm::Ecdsa384,
    Algorithm::Ecdsa521,
    Algorithm::Rsa2048,
    Algorithm::Rsa3072,
    Algorithm::Rsa4096,
];

#[test]
fn maps_only_supported_parameters_and_names() {
    for (algorithm, count) in [(0, 1), (1, 3), (2, 3)] {
        for parameter in 0..count {
            let value = Algorithm::from_ui(algorithm, parameter).unwrap();
            assert!(value.filename().starts_with("id_"));
        }
    }
    for (algorithm, parameter) in [(-1, 0), (1, -1), (1, 3), (2, 3), (3, 0)] {
        assert!(Algorithm::from_ui(algorithm, parameter).is_err());
    }
}

#[test]
fn preserves_comment_public_key_and_fingerprint_through_encryption() {
    let pair = generate(Algorithm::Ed25519, "测试 user@example", "", || Ok(())).unwrap();
    assert!(!pair.public_key.contains(['\r', '\n']));
    assert!(pair.public_key.ends_with(" 测试 user@example"));
    assert!(
        pair.private_key
            .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----\n")
    );
    let plain = PrivateKey::from_openssh(&*pair.private_key).unwrap();
    assert!(!plain.is_encrypted());
    let encrypted = plain.encrypt(&mut OsRng, " 密码🙂 ").unwrap();
    assert!(encrypted.is_encrypted());
    assert!(encrypted.decrypt("wrong").is_err());
    let decrypted = encrypted.decrypt(" 密码🙂 ").unwrap();
    assert_eq!(
        decrypted.public_key().to_openssh().unwrap(),
        pair.public_key
    );
    assert_eq!(
        decrypted.fingerprint(HashAlg::Sha256).to_string(),
        plain.fingerprint(HashAlg::Sha256).to_string()
    );
    assert_eq!(decrypted.comment(), "测试 user@example");
    let second = generate(Algorithm::Ed25519, "", "", || Ok(())).unwrap();
    assert_ne!(pair.public_key, second.public_key);
    self_check().unwrap();
}

#[test]
fn rejects_invalid_comments_and_oversized_passphrases_before_randomness() {
    assert_eq!(
        generate(Algorithm::Ed25519, "", "a\0b", || Ok(()))
            .err()
            .unwrap()
            .key,
        "ssh.passphrase_nul"
    );
    for comment in ["line\nbreak", "line\rbreak", "nul\0byte", &"x".repeat(1025)] {
        assert_eq!(
            generate(Algorithm::Ed25519, comment, "", || Ok(()))
                .err()
                .unwrap()
                .key,
            "ssh.comment"
        );
    }
    assert!(generate(Algorithm::Ed25519, &"x".repeat(1024), "", || Ok(())).is_ok());
    assert_eq!(
        generate(Algorithm::Ed25519, "", &"x".repeat(1025), || Ok(()))
            .err()
            .unwrap()
            .key,
        "ssh.passphrase_limit"
    );
}

struct FailingRng;
impl RngCore for FailingRng {
    fn next_u32(&mut self) -> u32 {
        unreachable!()
    }
    fn next_u64(&mut self) -> u64 {
        unreachable!()
    }
    fn fill_bytes(&mut self, _: &mut [u8]) {
        unreachable!()
    }
    fn try_fill_bytes(&mut self, _: &mut [u8]) -> Result<(), rand::Error> {
        Err(rand::Error::new(std::io::Error::other(
            "test entropy failure",
        )))
    }
}
impl CryptoRng for FailingRng {}

#[test]
fn cancels_inside_rsa_random_retries_and_reports_entropy_failure() {
    for algorithm in ALGORITHMS {
        let reads = Cell::new(0);
        let result = generate(algorithm, "", "", || {
            reads.set(reads.get() + 1);
            if reads.get() > 4 {
                Err(Issue::new("tool.cancelled"))
            } else {
                Ok(())
            }
        });
        assert_eq!(result.err().unwrap().key, "tool.cancelled");
        assert_eq!(
            with_rng(algorithm, "", "", FailingRng, || Ok(()))
                .err()
                .unwrap()
                .key,
            "ssh.random"
        );
    }
}

#[test]
#[ignore = "独立 OpenSSH 验收，显式运行且需安装 ssh-keygen"]
fn independent_openssh_compatibility_all_parameters_and_passphrases() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/temp");
    std::fs::create_dir_all(&folder).unwrap();
    let directory = tempfile::tempdir_in(folder).unwrap();
    for (index, algorithm) in ALGORITHMS.into_iter().enumerate() {
        for passphrase in ["", "test-passphrase"] {
            let pair = generate(algorithm, "compatibility-test", passphrase, || Ok(())).unwrap();
            let expected_fingerprint = PublicKey::from_openssh(&pair.public_key)
                .unwrap()
                .fingerprint(HashAlg::Sha256)
                .to_string();
            let path = directory
                .path()
                .join(format!("key-{index}-{}", passphrase.len()));
            super::super::files::save(&path, pair.private_key.as_bytes(), true, || Ok(())).unwrap();
            let exported = PrivateKey::read_openssh_file(&path).unwrap();
            assert_eq!(exported.is_encrypted(), !passphrase.is_empty());
            let exported = if exported.is_encrypted() {
                exported.decrypt(passphrase).unwrap()
            } else {
                exported
            };
            assert_eq!(exported.public_key().to_openssh().unwrap(), pair.public_key);
            let public = Command::new("ssh-keygen")
                .args(["-y", "-P", passphrase, "-f"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                public.status.success(),
                "{algorithm:?} 读取私钥失败: {}",
                String::from_utf8_lossy(&public.stderr)
            );
            let public = String::from_utf8(public.stdout).unwrap();
            assert_eq!(
                public.split_whitespace().take(2).collect::<Vec<_>>(),
                pair.public_key
                    .split_whitespace()
                    .take(2)
                    .collect::<Vec<_>>()
            );
            let public_path = path.with_extension("pub");
            std::fs::write(&public_path, format!("{}\n", pair.public_key)).unwrap();
            let fingerprint = Command::new("ssh-keygen")
                .args(["-l", "-E", "sha256", "-f"])
                .arg(&public_path)
                .output()
                .unwrap();
            assert!(fingerprint.status.success());
            assert!(
                String::from_utf8(fingerprint.stdout)
                    .unwrap()
                    .split_whitespace()
                    .any(|word| word == expected_fingerprint)
            );
            let rewritten = Command::new("ssh-keygen")
                .args(["-p", "-P", passphrase, "-N", "replacement-test", "-f"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                rewritten.status.success(),
                "{algorithm:?} 重写口令失败: {}",
                String::from_utf8_lossy(&rewritten.stderr)
            );
            let rewritten = PrivateKey::read_openssh_file(&path).unwrap();
            assert!(rewritten.is_encrypted());
            let reopened = Command::new("ssh-keygen")
                .args(["-y", "-P", "replacement-test", "-f"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(reopened.status.success(), "{algorithm:?} 新口令回读失败");
            assert_eq!(
                rewritten.fingerprint(HashAlg::Sha256).to_string(),
                expected_fingerprint
            );
            assert_eq!(
                String::from_utf8(reopened.stdout).unwrap().trim_end(),
                pair.public_key
            );
            eprintln!(
                "{algorithm:?} {} compatibility passed",
                if passphrase.is_empty() {
                    "plain"
                } else {
                    "encrypted"
                }
            );
        }
    }
}
