use super::{STREAM_BUFFER_POOL_LIMIT, STREAM_BUFFER_SIZE};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(super) struct StreamBufferPool {
    inner: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl StreamBufferPool {
    pub(super) fn take(&self) -> StreamBuffer {
        let bytes = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop()
            .unwrap_or_else(|| vec![0; STREAM_BUFFER_SIZE]);
        StreamBuffer {
            bytes,
            pool: self.clone(),
        }
    }

    #[cfg(test)]
    pub(super) fn observe(&self) -> PoolObserver {
        PoolObserver(Arc::downgrade(&self.inner))
    }
}

pub(super) struct StreamBuffer {
    bytes: Vec<u8>,
    pool: StreamBufferPool,
}

impl StreamBuffer {
    pub(super) fn as_mut(&mut self) -> &mut [u8] {
        self.bytes.as_mut_slice()
    }

    pub(super) fn filled(&self, len: usize) -> &[u8] {
        &self.bytes[..len]
    }
}

impl Drop for StreamBuffer {
    fn drop(&mut self) {
        let bytes = std::mem::take(&mut self.bytes);
        let mut pool = self
            .pool
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if pool.len() < STREAM_BUFFER_POOL_LIMIT {
            pool.push(bytes);
        }
    }
}

#[cfg(test)]
pub(super) struct PoolObserver(std::sync::Weak<Mutex<Vec<Vec<u8>>>>);

#[cfg(test)]
impl PoolObserver {
    pub(super) fn retained_buffers(&self) -> Option<usize> {
        self.0.upgrade().map(|inner| {
            inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_pools_reuse_their_own_buffers_and_release_the_last_owner() {
        let pool = StreamBufferPool::default();
        let observer = pool.observe();
        let mut buffer = pool.take();
        let allocation = buffer.as_mut().as_ptr();
        drop(buffer);
        assert_eq!(observer.retained_buffers(), Some(1));
        let mut reused = pool.take();
        assert_eq!(reused.as_mut().as_ptr(), allocation);

        let other = StreamBufferPool::default();
        let other_observer = other.observe();
        drop(other.take());
        drop(pool);
        assert_eq!(observer.retained_buffers(), Some(0));
        drop(reused);
        assert_eq!(observer.retained_buffers(), None);
        assert_eq!(other_observer.retained_buffers(), Some(1));
        drop(other);
        assert_eq!(other_observer.retained_buffers(), None);
    }

    #[test]
    fn returned_buffers_stay_bounded() {
        let pool = StreamBufferPool::default();
        let buffers = (0..STREAM_BUFFER_POOL_LIMIT + 1)
            .map(|_| pool.take())
            .collect::<Vec<_>>();
        drop(buffers);
        assert_eq!(
            pool.observe().retained_buffers(),
            Some(STREAM_BUFFER_POOL_LIMIT)
        );
    }
}
