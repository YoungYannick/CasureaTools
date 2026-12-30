use crate::tools::Issue;
use rand::{CryptoRng, RngCore, rngs::OsRng};
use ssh_key::{EcdsaCurve, LineEnding, PrivateKey, private::RsaKeypair};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use zeroize::Zeroizing;

const COMMENT_LIMIT: usize = 1024;
const PASSPHRASE_LIMIT: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Algorithm {
    Ed25519,
    Ecdsa256,
    Ecdsa384,
    Ecdsa521,
    Rsa2048,
    Rsa3072,
    Rsa4096,
}

impl Algorithm {
    pub(super) fn from_ui(algorithm: i32, parameter: i32) -> Result<Self, Issue> {
        match (algorithm, parameter) {
            (0, _) => Ok(Self::Ed25519),
            (1, 0) => Ok(Self::Ecdsa256),
            (1, 1) => Ok(Self::Ecdsa384),
            (1, 2) => Ok(Self::Ecdsa521),
            (2, 0) => Ok(Self::Rsa2048),
            (2, 1) => Ok(Self::Rsa3072),
            (2, 2) => Ok(Self::Rsa4096),
            _ => Err(Issue::new("tool.invalid")),
        }
    }

    pub(super) fn filename(self) -> &'static str {
        match self {
            Self::Ed25519 => "id_ed25519",
            Self::Ecdsa256 | Self::Ecdsa384 | Self::Ecdsa521 => "id_ecdsa",
            Self::Rsa2048 | Self::Rsa3072 | Self::Rsa4096 => "id_rsa",
        }
    }

    fn rsa_bits(self) -> Option<usize> {
        match self {
            Self::Rsa2048 => Some(2048),
            Self::Rsa3072 => Some(3072),
            Self::Rsa4096 => Some(4096),
            _ => None,
        }
    }

    fn ssh_algorithm(self) -> ssh_key::Algorithm {
        match self {
            Self::Ed25519 => ssh_key::Algorithm::Ed25519,
            Self::Ecdsa256 => ssh_key::Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
            Self::Ecdsa384 => ssh_key::Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP384,
            },
            Self::Ecdsa521 => ssh_key::Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP521,
            },
            _ => ssh_key::Algorithm::Rsa { hash: None },
        }
    }
}

pub(super) struct KeyPair {
    pub(super) algorithm: Algorithm,
    pub(super) public_key: String,
    pub(super) private_key: Zeroizing<String>,
}

// 上游 RSA 和曲线随机接口没有可返回取消错误的位置，局部展开可立即退出其重试循环
// 使用 resume_unwind 避免触发全局 panic 日志，只捕获本模块的退出值，其他异常继续传播
struct Abort(Issue);

struct CheckedRng<'a, R, F> {
    inner: R,
    check: &'a F,
}

impl<R: RngCore, F: Fn() -> Result<(), Issue>> RngCore for CheckedRng<'_, R, F> {
    fn next_u32(&mut self) -> u32 {
        let mut bytes = [0; 4];
        self.fill_bytes(&mut bytes);
        u32::from_le_bytes(bytes)
    }

    fn next_u64(&mut self) -> u64 {
        let mut bytes = [0; 8];
        self.fill_bytes(&mut bytes);
        u64::from_le_bytes(bytes)
    }

    fn fill_bytes(&mut self, bytes: &mut [u8]) {
        if let Err(issue) = (self.check)() {
            resume_unwind(Box::new(Abort(issue)));
        }
        if self.inner.try_fill_bytes(bytes).is_err() {
            resume_unwind(Box::new(Abort(Issue::new("ssh.random"))));
        }
    }

    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), rand::Error> {
        self.fill_bytes(bytes);
        Ok(())
    }
}

impl<R: CryptoRng, F> CryptoRng for CheckedRng<'_, R, F> {}

fn with_rng<R: RngCore + CryptoRng, F: Fn() -> Result<(), Issue>>(
    algorithm: Algorithm,
    comment: &str,
    passphrase: &str,
    source: R,
    check: F,
) -> Result<KeyPair, Issue> {
    check()?;
    if comment.len() > COMMENT_LIMIT || comment.contains(['\r', '\n', '\0']) {
        return Err(Issue::new("ssh.comment"));
    }
    if passphrase.contains('\0') {
        return Err(Issue::new("ssh.passphrase_nul"));
    }
    if passphrase.len() > PASSPHRASE_LIMIT {
        return Err(Issue::new("ssh.passphrase_limit"));
    }
    let mut rng = CheckedRng {
        inner: source,
        check: &check,
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut private = if let Some(bits) = algorithm.rsa_bits() {
            PrivateKey::new(RsaKeypair::random(&mut rng, bits)?.into(), comment)?
        } else {
            let mut key = PrivateKey::random(&mut rng, algorithm.ssh_algorithm())?;
            key.set_comment(comment);
            key
        };
        check().map_err(Abort)?;
        let public_key = private.public_key().to_openssh()?;
        if !passphrase.is_empty() {
            private = private.encrypt(&mut rng, passphrase)?;
        }
        check().map_err(Abort)?;
        let private_key = private.to_openssh(LineEnding::LF)?;
        Ok(KeyPair {
            algorithm,
            public_key,
            private_key,
        })
    }));
    match result {
        Ok(result) => result.map_err(|issue: GenerateError| match issue {
            GenerateError::Stopped(Abort(issue)) => issue,
            GenerateError::Crypto => Issue::new("ssh.generate"),
        }),
        Err(payload) => match payload.downcast::<Abort>() {
            Ok(abort) => Err(abort.0),
            Err(other) => resume_unwind(other),
        },
    }
}

enum GenerateError {
    Stopped(Abort),
    Crypto,
}

impl From<Abort> for GenerateError {
    fn from(issue: Abort) -> Self {
        Self::Stopped(issue)
    }
}

impl From<ssh_key::Error> for GenerateError {
    fn from(_: ssh_key::Error) -> Self {
        Self::Crypto
    }
}

pub(super) fn generate(
    algorithm: Algorithm,
    comment: &str,
    passphrase: &str,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<KeyPair, Issue> {
    with_rng(algorithm, comment, passphrase, OsRng, check)
}

pub(super) fn self_check() -> Result<(), Issue> {
    let pair = generate(Algorithm::Ed25519, "", "", || Ok(()))?;
    let private =
        PrivateKey::from_openssh(&*pair.private_key).map_err(|_| Issue::new("ssh.generate"))?;
    let encrypted = private
        .encrypt(&mut OsRng, "self-check")
        .map_err(|_| Issue::new("ssh.generate"))?;
    let decrypted = encrypted
        .decrypt("self-check")
        .map_err(|_| Issue::new("ssh.generate"))?;
    if decrypted.public_key().to_openssh().ok().as_deref() != Some(pair.public_key.as_str()) {
        return Err(Issue::new("ssh.generate"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
