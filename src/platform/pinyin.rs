#[cfg(not(windows))]
pub fn romanize(_: &str) -> Option<String> {
    None
}

#[cfg(windows)]
pub fn romanize(text: &str) -> Option<String> {
    if text.is_ascii() {
        return None;
    }
    thread_local! {
        static CONVERTER: Option<icu::Converter> = icu::Converter::new();
    }
    CONVERTER.with(|converter| converter.as_ref()?.convert(text))
}

#[cfg(windows)]
mod icu {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;
    type Open =
        unsafe extern "C" fn(*const u16, i32, i32, *const u16, i32, Handle, *mut i32) -> Handle;
    type Convert = unsafe extern "C" fn(Handle, *mut u16, *mut i32, i32, i32, *mut i32, *mut i32);
    type Close = unsafe extern "C" fn(Handle);

    pub(super) struct Converter {
        _library: Library,
        handle: Handle,
        convert: Convert,
        close: Close,
    }

    impl Converter {
        pub(super) fn new() -> Option<Self> {
            // 仅使用系统自带的 ICU，缺少转换接口时仍能按原文检索
            let id: Vec<u16> = "Han-Latin; Latin-ASCII".encode_utf16().collect();
            let mut status = 0;
            // 函数签名对应 ICU 的 C 接口，库的生命周期覆盖转换器及其析构
            unsafe {
                let library =
                    Library::load_with_flags("icu.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                let open = *library.get::<Open>(b"utrans_openU").ok()?;
                let convert = *library.get::<Convert>(b"utrans_transUChars").ok()?;
                let close = *library.get::<Close>(b"utrans_close").ok()?;
                let handle = open(
                    id.as_ptr(),
                    id.len() as i32,
                    0,
                    null(),
                    0,
                    null_mut(),
                    &mut status,
                );
                if handle.is_null() {
                    return None;
                }
                let converter = Self {
                    _library: library,
                    handle,
                    convert,
                    close,
                };
                (status <= 0).then_some(converter)
            }
        }

        pub(super) fn convert(&self, text: &str) -> Option<String> {
            let mut buffer: Vec<u16> = text.encode_utf16().collect();
            let mut length = i32::try_from(buffer.len()).ok()?;
            let mut limit = length;
            let capacity = length.checked_mul(8)?.checked_add(1)?;
            buffer.resize(capacity as usize, 0);
            let mut status = 0;
            // 原地转换，容量和有效长度均按 UTF-16 编码单元传递
            unsafe {
                (self.convert)(
                    self.handle,
                    buffer.as_mut_ptr(),
                    &mut length,
                    capacity,
                    0,
                    &mut limit,
                    &mut status,
                );
            }
            if status > 0 || !(0..=capacity).contains(&length) {
                return None;
            }
            let result = String::from_utf16(&buffer[..length as usize]).ok()?;
            (result != text).then_some(result)
        }
    }

    impl Drop for Converter {
        fn drop(&mut self) {
            unsafe { (self.close)(self.handle) };
        }
    }
}
