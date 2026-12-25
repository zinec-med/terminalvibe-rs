//! Memory two programs share: the engine draws into it, the window shows it. The engine tells its number for it, and the
//! window, which started the engine, gets to it by that number.
#![allow(dead_code)] // each uses its half
/// macOS: the engine isn't built for it yet, so there is nobody to share with.
#[cfg(target_os = "macos")]
mod os {
    pub struct Memory { pub at: *mut u8 }
    impl Memory { pub fn new(_: usize) -> Option<Memory> { None } pub fn number(&self) -> i64 { -1 } pub fn of(_: &std::process::Child, _: i64, _: usize) -> Option<Memory> { None } }
}
#[cfg(target_os = "linux")]
mod os {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    pub struct Memory { fd: Option<OwnedFd>, pub at: *mut u8, len: usize }
    fn map(fd: i32, len: usize) -> Option<*mut u8> { let at = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0) }; (at != libc::MAP_FAILED).then(|| at.cast()) }
    impl Memory {
        pub fn new(len: usize) -> Option<Memory> {
            unsafe {
                let fd = libc::memfd_create(c"page".as_ptr(), libc::MFD_CLOEXEC);
                if fd < 0 { return None; }
                let fd = OwnedFd::from_raw_fd(fd);
                if libc::ftruncate(fd.as_raw_fd(), len as i64) != 0 { return None; }
                Some(Memory { at: map(fd.as_raw_fd(), len)?, fd: Some(fd), len })
            }
        }
        pub fn number(&self) -> i64 { self.fd.as_ref().map_or(-1, |f| f.as_raw_fd().into()) }
        pub fn of(child: &std::process::Child, number: i64, len: usize) -> Option<Memory> {
            let f = std::fs::File::options().read(true).write(true).open(format!("/proc/{}/fd/{number}", child.id())).ok()?;
            if (f.metadata().ok()?.len() as usize) < len { return None; }
            Some(Memory { fd: None, at: map(f.as_raw_fd(), len)?, len })
        }
    }
    impl Drop for Memory { fn drop(&mut self) { unsafe { libc::munmap(self.at.cast(), self.len); } } }
}
#[cfg(windows)]
mod os {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::*, System::{Memory::*, Threading::GetCurrentProcess}};
    pub struct Memory { h: HANDLE, pub at: *mut u8 }
    fn map(h: HANDLE, len: usize) -> Option<Memory> {
        let at = unsafe { MapViewOfFile(h, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, len) }; // refused when it is smaller
        if at.Value.is_null() { unsafe { CloseHandle(h); } return None; }
        Some(Memory { h, at: at.Value.cast() })
    }
    impl Memory {
        pub fn new(len: usize) -> Option<Memory> { let h = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, (len as u64 >> 32) as u32, len as u32, std::ptr::null()) }; if h.is_null() { return None; } map(h, len) }
        pub fn number(&self) -> i64 { self.h as isize as i64 }
        pub fn of(child: &std::process::Child, number: i64, len: usize) -> Option<Memory> {
            let mut h = std::ptr::null_mut();
            if unsafe { DuplicateHandle(child.as_raw_handle(), number as isize as HANDLE, GetCurrentProcess(), &mut h, 0, 0, DUPLICATE_SAME_ACCESS) } == 0 { return None; }
            map(h, len)
        }
    }
    impl Drop for Memory { fn drop(&mut self) { unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at.cast() }); CloseHandle(self.h); } } }
}
pub use os::Memory;
