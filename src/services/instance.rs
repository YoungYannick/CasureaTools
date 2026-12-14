use super::path_service::Paths;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};

pub struct Instance {
    // 锁随文件句柄释放，异常退出后的空文件无需人工删除
    _lock: File,
    paths: Paths,
}

impl Instance {
    pub fn acquire(paths: &Paths) -> io::Result<Option<Self>> {
        let lock = paths.work.join("instance.lock");
        paths.check_file(&lock)?;
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                _lock: file,
                paths: paths.clone(),
            })),
            Err(TryLockError::Error(error)) => Err(error),
            Err(TryLockError::WouldBlock) => {
                let request = paths.work.join("activate.request");
                paths.check_file(&request)?;
                match File::create_new(request) {
                    Ok(_) => Ok(None),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(None),
                    Err(e) => Err(e),
                }
            }
        }
    }

    pub fn take_activation(&self) -> io::Result<bool> {
        let request = self.paths.work.join("activate.request");
        if !request.try_exists()? {
            return Ok(false);
        }
        self.paths.check_file(&request)?;
        fs::remove_file(request)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;

    #[test]
    fn activation_is_bound_to_directory_and_lock_lifetime() {
        let (_first, paths) = fixture();
        let (_other, other) = fixture();
        let primary = Instance::acquire(&paths).unwrap().unwrap();
        let independent = Instance::acquire(&other).unwrap().unwrap();
        assert!(Instance::acquire(&paths).unwrap().is_none());
        assert!(Instance::acquire(&paths).unwrap().is_none());
        assert!(!independent.take_activation().unwrap());
        assert!(primary.take_activation().unwrap());
        assert!(!primary.take_activation().unwrap());
        drop(primary);
        assert!(Instance::acquire(&paths).unwrap().is_some());
    }
}
