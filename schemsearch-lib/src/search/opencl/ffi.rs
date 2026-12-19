//! The subset of the OpenCL 1.2 ABI used by the scanner. All symbols are
//! resolved together, only when an OpenClSearcher is constructed.
use std::ffi::{c_char, c_void, CStr};

pub(super) type Handle = *mut c_void;
type ContextCallback = unsafe extern "system" fn(*const c_char, *const c_void, usize, Handle);
type BuildCallback = unsafe extern "system" fn(Handle, Handle);

#[cfg(unix)]
mod loader {
    use super::*;

    #[cfg_attr(
        any(target_os = "linux", target_os = "android", target_os = "solaris"),
        link(name = "dl")
    )]
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: i32) -> Handle;
        #[link_name = "dlsym"]
        pub(super) fn symbol(lib: Handle, name: *const c_char) -> Handle;
        #[link_name = "dlclose"]
        pub(super) fn close(lib: Handle) -> i32;
    }

    pub(super) fn open() -> Handle {
        const RTLD_NOW: i32 = 2;
        #[cfg(target_os = "macos")]
        let names = [c"/System/Library/Frameworks/OpenCL.framework/OpenCL"];
        #[cfg(not(target_os = "macos"))]
        let names = [c"libOpenCL.so.1", c"libOpenCL.so"];
        for name in names {
            // SAFETY: name is NUL-terminated and lives through the call.
            let lib = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
            if !lib.is_null() {
                return lib;
            }
        }
        std::ptr::null_mut()
    }
}

#[cfg(windows)]
mod loader {
    use super::*;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        #[link_name = "GetProcAddress"]
        pub(super) fn symbol(lib: Handle, name: *const c_char) -> Handle;
        #[link_name = "FreeLibrary"]
        pub(super) fn close(lib: Handle) -> i32;
    }

    pub(super) fn open() -> Handle {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        const NAME: [u16; 11] = [
            b'O' as u16,
            b'p' as u16,
            b'e' as u16,
            b'n' as u16,
            b'C' as u16,
            b'L' as u16,
            b'.' as u16,
            b'd' as u16,
            b'l' as u16,
            b'l' as u16,
            0,
        ];
        // SAFETY: NAME is NUL-terminated UTF-16 and file must be null.
        unsafe { LoadLibraryExW(NAME.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
    }
}

struct Library(Handle);
impl Library {
    fn symbol(&self, name: &CStr) -> Result<Handle, String> {
        // SAFETY: the library is open for the entire lookup.
        let ptr = unsafe { loader::symbol(self.0, name.as_ptr()) };
        if ptr.is_null() {
            Err(format!("missing OpenCL symbol {}", name.to_string_lossy()))
        } else {
            Ok(ptr)
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the loader reference.
        unsafe { loader::close(self.0) };
    }
}

// "system" selects the C calling convention on Unix and WINAPI on Windows.
macro_rules! api {
    ($($name:ident($($arg:ty),*) -> $ret:ty;)+) => {
        #[allow(non_snake_case)]
        pub(super) struct Api {
            $(pub(super) $name: unsafe extern "system" fn($($arg),*) -> $ret,)+
            _library: Library,
        }

        impl Api {
            pub(super) fn load() -> Result<Self, String> {
                let handle = loader::open();
                if handle.is_null() {
                    return Err("could not load the OpenCL runtime".into());
                }
                let lib = Library(handle);
                Ok(Self {
                    $($name: {
                        let name = CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()).unwrap();
                        let ptr = lib.symbol(name)?;
                        // SAFETY: each signature below matches its named OpenCL
                        // entry point. The Api keeps the library loaded.
                        unsafe { std::mem::transmute::<Handle, unsafe extern "system" fn($($arg),*) -> $ret>(ptr) }
                    },)+
                    _library: lib,
                })
            }
        }
    };
}

api! {
    clGetPlatformIDs(u32, *mut Handle, *mut u32) -> i32;
    clGetDeviceIDs(Handle, u64, u32, *mut Handle, *mut u32) -> i32;
    clGetDeviceInfo(Handle, u32, usize, Handle, *mut usize) -> i32;
    clCreateContext(*const isize, u32, *const Handle, Option<ContextCallback>, Handle, *mut i32) -> Handle;
    clReleaseContext(Handle) -> i32;
    clCreateProgramWithSource(Handle, u32, *const *const c_char, *const usize, *mut i32) -> Handle;
    clBuildProgram(Handle, u32, *const Handle, *const c_char, Option<BuildCallback>, Handle) -> i32;
    clGetProgramBuildInfo(Handle, Handle, u32, usize, Handle, *mut usize) -> i32;
    clReleaseProgram(Handle) -> i32;
    clCreateCommandQueue(Handle, Handle, u64, *mut i32) -> Handle;
    clReleaseCommandQueue(Handle) -> i32;
    clCreateKernel(Handle, *const c_char, *mut i32) -> Handle;
    clReleaseKernel(Handle) -> i32;
    clCreateBuffer(Handle, u64, usize, Handle, *mut i32) -> Handle;
    clReleaseMemObject(Handle) -> i32;
    clSetKernelArg(Handle, u32, usize, *const c_void) -> i32;
    clEnqueueNDRangeKernel(Handle, Handle, u32, *const usize, *const usize, *const usize, u32, *const Handle, *mut Handle) -> i32;
    clEnqueueReadBuffer(Handle, Handle, u32, usize, usize, Handle, u32, *const Handle, *mut Handle) -> i32;
    clReleaseEvent(Handle) -> i32;
    clFinish(Handle) -> i32;
}
