//! IRMC.dll —— 把 IR 文本编成目标文件（一条 IR 一个 `.bfo`，全部落磁盘）。
//!
//! 这一层只做"汇编"：不链接、不执行。跳转还是悬空的（rel32 先写 0），
//! 目标行号记在目标文件末尾的重定位表里，交给 MCRT.dll 打包时回填。
//!
//! C ABI（UTF-8 文本，返回值里给的都是堆上的 C 字符串，用完 `irmc_free`）：
//!
//! ```c
//!   const char* irmc_version(void);
//!   int32_t     irmc_emit(const char* ir, const char* out_dir, char** out_err);
//!   int32_t     irmc_obj_count(const char* dir);
//!   void        irmc_free(char* p);
//! ```

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::Path;

use bf_ir::{mc, obj, parse_ir};

static V: &[u8] = b"irmc 0.8.0 (IR -> OBJ, one .bfo per instruction)\0";

#[no_mangle]
pub extern "C" fn irmc_version() -> *const c_char {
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

/// IR 文本 -> 目录里一堆 `.bfo`；返回写出的目标文件数，失败返回 -1
#[no_mangle]
pub extern "C" fn irmc_emit(
    ir: *const c_char,
    out_dir: *const c_char,
    out_err: *mut *mut c_char,
) -> i32 {
    let r = (|| -> Result<usize, String> {
        let text = unsafe { cstr(ir)? };
        let dir = unsafe { cstr(out_dir)? };
        let ops = parse_ir(&text)?;
        if ops.is_empty() {
            return Err("IR 是空的".to_string());
        }
        let chunks = mc::assemble_chunks(&ops);
        obj::emit_dir(&chunks, Path::new(&dir))
    })();

    match r {
        Ok(n) => n as i32,
        Err(e) => {
            unsafe { set_err(out_err, &e) };
            -1
        }
    }
}

/// 目录里有多少个 `.bfo`（不算解码，只数文件）
#[no_mangle]
pub extern "C" fn irmc_obj_count(dir: *const c_char) -> i32 {
    let r = (|| -> Result<i32, String> {
        let d = unsafe { cstr(dir)? };
        let rd = std::fs::read_dir(&d).map_err(|e| e.to_string())?;
        Ok(rd
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .map(|x| x.eq_ignore_ascii_case("bfo"))
                    .unwrap_or(false)
            })
            .count() as i32)
    })();
    r.unwrap_or(-1)
}

#[no_mangle]
pub extern "C" fn irmc_free(p: *mut c_char) {
    if p.is_null() {
        return;
    }
    unsafe {
        drop(CString::from_raw(p));
    }
}
