//! MCRT.dll —— 打包器 + 运行时。
//!
//! 读一个目录里的 `.bfo` 目标文件，回填所有跳转、补前言尾声，写成一个
//! `.bfx` 可执行镜像；再把它映射成可执行内存并调用。
//!
//! C ABI（UTF-8 文本，错误串用完 `mcrt_free`）：
//!
//! ```c
//!   const char* mcrt_version(void);
//!   int32_t     mcrt_pack(const char* obj_dir, const char* out_file, char** out_err);
//!   int32_t     mcrt_run_file(const char* image_file, char** out_err);
//!   int32_t     mcrt_run_dir(const char* obj_dir, char** out_err);
//!   void        mcrt_free(char* p);
//! ```

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::Path;

use bf_ir::obj;

static V: &[u8] = b"mcrt 0.8.0 (OBJ -> BFX, pack + run)\0";

#[no_mangle]
pub extern "C" fn mcrt_version() -> *const c_char {
    V.as_ptr() as *const c_char
}

unsafe fn set_err(out_err: *mut *mut c_char, msg: &str) {
    if out_err.is_null() {
        return;
    }
    let c = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    *out_err = c.into_raw();
}

unsafe fn cstr(p: *const c_char) -> Result<String, String> {
    if p.is_null() {
        return Err("空指针".to_string());
    }
    CStr::from_ptr(p)
        .to_str()
        .map(|s| s.to_string())
        .map_err(|_| "不是合法 UTF-8".to_string())
}

/// 目标文件目录 -> `.bfx` 镜像文件；返回镜像字节数，失败返回 -1
#[no_mangle]
pub extern "C" fn mcrt_pack(
    obj_dir: *const c_char,
    out_file: *const c_char,
    out_err: *mut *mut c_char,
) -> i32 {
    let r = (|| -> Result<usize, String> {
        let dir = unsafe { cstr(obj_dir)? };
        let out = unsafe { cstr(out_file)? };
        let img = obj::link_dir(Path::new(&dir))?;
        std::fs::write(&out, &img).map_err(|e| format!("写 {out} 失败: {e}"))?;
        Ok(img.len())
    })();

    match r {
        Ok(n) => n as i32,
        Err(e) => {
            unsafe { set_err(out_err, &e) };
            -1
        }
    }
}

/// 跑一个 `.bfx` 文件；返回程序返回值，失败返回 -1
#[no_mangle]
pub extern "C" fn mcrt_run_file(image_file: *const c_char, out_err: *mut *mut c_char) -> i32 {
    let r = (|| -> Result<i32, String> {
        let p = unsafe { cstr(image_file)? };
        obj::run_image_file(Path::new(&p))
    })();

    match r {
        Ok(rc) => rc,
        Err(e) => {
            unsafe { set_err(out_err, &e) };
            -1
        }
    }
}

/// 打包并直接跑（不落镜像文件）；返回程序返回值，失败返回 -1
#[no_mangle]
pub extern "C" fn mcrt_run_dir(obj_dir: *const c_char, out_err: *mut *mut c_char) -> i32 {
    let r = (|| -> Result<i32, String> {
        let dir = unsafe { cstr(obj_dir)? };
        let img = obj::link_dir(Path::new(&dir))?;
        obj::run_image(&img)
    })();

    match r {
        Ok(rc) => rc,
        Err(e) => {
            unsafe { set_err(out_err, &e) };
            -1
        }
    }
}

#[no_mangle]
pub extern "C" fn mcrt_free(p: *mut c_char) {
    if p.is_null() {
        return;
    }
    unsafe {
        drop(CString::from_raw(p));
    }
}
