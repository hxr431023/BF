//! C ABI 导出层 —— 编译产物即 `BF-IR.dll`
//!
//! 只做编译（BF 源码 → 文本 IR），不提供执行接口。
//!
//! 导出函数：
//!   bfc_version()   版本字符串（静态，无需释放）
//!   bfc_compile()   BF 源码 -> IR 文本
//!   bfc_free()      释放 bfc_compile 返回的字符串

use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::ptr;

use crate::{compile, to_ir_text};

const OK: c_int = 0;
const ERR: c_int = 1;

fn to_c(s: &str) -> *mut c_char {
    let clean = s.replace('\0', "");
    match CString::new(clean) {
        Ok(c) => c.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

/// 版本字符串，返回静态内存，**不要**用 bfc_free 释放。
#[no_mangle]
pub extern "C" fn bfc_version() -> *const c_char {
    static V: &[u8] = b"bfc 0.8.0 (BF-IR)\0";
    V.as_ptr() as *const c_char
}

/// BF 源码 -> 文本 IR。
///
/// 成功返回 0，`*out_ir` 收到新分配的 C 字符串（用 `bfc_free` 释放）；
/// 失败返回 1，`*out_err` 收到错误信息（UTF-8）。
/// `out_ir` / `out_err` 允许传 NULL。
///
/// # Safety
/// `src` 可指向任意字节；当 `src_len > 0` 时必须有效。
#[no_mangle]
pub unsafe extern "C" fn bfc_compile(
    src: *const u8,
    src_len: usize,
    out_ir: *mut *mut c_char,
    out_err: *mut *mut c_char,
) -> c_int {
    if !out_ir.is_null() {
        *out_ir = ptr::null_mut();
    }
    if !out_err.is_null() {
        *out_err = ptr::null_mut();
    }

    if src.is_null() && src_len != 0 {
        if !out_err.is_null() {
            *out_err = to_c("src is NULL but src_len is not 0");
        }
        return ERR;
    }

    let bytes: &[u8] = if src_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(src, src_len)
    };

    match compile(bytes) {
        Ok(ops) => {
            if !out_ir.is_null() {
                *out_ir = to_c(&to_ir_text(&ops));
            }
            OK
        }
        Err(e) => {
            if !out_err.is_null() {
                *out_err = to_c(&e);
            }
            ERR
        }
    }
}

/// 释放 `bfc_compile` 返回的字符串。
///
/// # Safety
/// 只能传 `bfc_compile` 返回过的指针，且只释放一次。
#[no_mangle]
pub unsafe extern "C" fn bfc_free(p: *mut c_char) {
    if !p.is_null() {
        drop(CString::from_raw(p));
    }
}
