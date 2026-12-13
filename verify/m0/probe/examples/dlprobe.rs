fn main() {
    unsafe {
        let lib = libc::dlopen(std::ffi::CString::new("/tmp/shimtest/libt04.dylib").unwrap().as_ptr(), libc::RTLD_NOW);
        println!("handle: {lib:p}");
        if lib.is_null() {
            let e = libc::dlerror();
            println!("dlerror: {}", std::ffi::CStr::from_ptr(e).to_string_lossy());
            return;
        }
        for name in ["_callret2", "callret2"] {
            let p = libc::dlsym(lib, std::ffi::CString::new(name).unwrap().as_ptr());
            println!("dlsym({name}) = {p:p}");
        }
    }
}
