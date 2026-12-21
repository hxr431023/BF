//! IR -> x86-64 机器码（Windows x64），以及在内存里直接跑这段机器码。
//!
//! 布局约定（一次 `Run` 的样子）：
//!
//! ```text
//!   rbx = 纸带基址（负偏移可用，基址在中间）
//!   r14 = 临时变量区（_1 _2 ...，一个变量一个字节）
//!   r12 = putchar，r13 = getchar（msvcrt）
//! ```
//!
//! 生成的函数原型（C ABI，Windows x64）：
//!
//! ```c
//!   int fn(struct Ctx*);   // Ctx { uint8_t* tape; uint8_t* temp; void* putchar; void* getchar; }
//! ```
//!
//! 每条 IR 指令对应一段机器码，`Asm::lines[i]` 就是第 i 条 IR 指令的代码起点，
//! 最后一项是代码总长 —— 两个 `Jz` / `Jnz` 的 rel32 就按它算。

use crate::Op;

/// 传给机器码的上下文，字段顺序必须和汇编出的偏移一致（0/8/16/24）
#[repr(C)]
pub struct Ctx {
    pub tape: *mut u8,
    pub temp: *mut u8,
    pub putchar: usize,
    pub getchar: usize,
}

pub struct Asm {
    pub code: Vec<u8>,
    /// `lines[i]` = 第 i 条 IR 的起点；`lines[ops.len()]` = 代码末尾
    pub lines: Vec<usize>,
}

fn i32le(v: &mut Vec<u8>, x: i32) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn disp(v: &mut Vec<u8>, off: isize) {
    i32le(v, off as i32);
}

// ---- 纸带 [rbx + disp32] ----
fn add_cell(v: &mut Vec<u8>, off: isize, imm: u8) {
    v.extend_from_slice(&[0x80, 0x83]);
    disp(v, off);
    v.push(imm);
}
fn sub_cell(v: &mut Vec<u8>, off: isize, imm: u8) {
    v.extend_from_slice(&[0x80, 0xAB]);
    disp(v, off);
    v.push(imm);
}
fn cmp_cell_zero(v: &mut Vec<u8>, off: isize) {
    v.extend_from_slice(&[0x80, 0xBB]);
    disp(v, off);
    v.push(0x00);
}
fn movzx_eax_cell(v: &mut Vec<u8>, off: isize) {
    v.extend_from_slice(&[0x0F, 0xB6, 0x83]);
    disp(v, off);
}
fn movzx_ecx_cell(v: &mut Vec<u8>, off: isize) {
    v.extend_from_slice(&[0x0F, 0xB6, 0x8B]);
    disp(v, off);
}
fn store_al_cell(v: &mut Vec<u8>, off: isize) {
    v.extend_from_slice(&[0x88, 0x83]);
    disp(v, off);
}

// ---- 临时变量 [r14 + disp32] ----
fn store_al_tmp(v: &mut Vec<u8>, idx: u32) {
    v.extend_from_slice(&[0x41, 0x88, 0x86]);
    disp(v, idx as isize);
}
fn load_al_tmp(v: &mut Vec<u8>, idx: u32) {
    v.extend_from_slice(&[0x41, 0x8A, 0x86]);
    disp(v, idx as isize);
}
fn add_tmp_al(v: &mut Vec<u8>, idx: u32) {
    v.extend_from_slice(&[0x41, 0x00, 0x86]);
    disp(v, idx as isize);
}
fn sub_tmp_al(v: &mut Vec<u8>, idx: u32) {
    v.extend_from_slice(&[0x41, 0x28, 0x86]);
    disp(v, idx as isize);
}
fn movzx_eax_tmp(v: &mut Vec<u8>, idx: u32) {
    v.extend_from_slice(&[0x41, 0x0F, 0xB6, 0x86]);
    disp(v, idx as isize);
}
fn movzx_ecx_tmp(v: &mut Vec<u8>, idx: u32) {
    v.extend_from_slice(&[0x41, 0x0F, 0xB6, 0x8E]);
    disp(v, idx as isize);
}

/// 一条 IR 指令编出来的一段机器码 —— 这就是一个"目标文件"的正文
#[derive(Clone, Debug, Default)]
pub struct Chunk {
    /// 这条指令在 IR 里的行号
    pub line: u32,
    /// 机器码字节
    pub code: Vec<u8>,
    /// 待重定位：rel32 字段在 `code` 里的偏移 + 指向哪里
    pub relocs: Vec<Reloc>,
}

/// 重定位的类型：跳去某条 IR，还是跳去控制台 lib 的跳板
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocKind {
    /// 跳到第 `target` 条 IR 指令
    Line,
    /// 跳到控制台 lib 的 `__bf_putchar`
    Putchar,
    /// 跳到控制台 lib 的 `__bf_getchar`
    Getchar,
}

/// 一个待回填的 rel32：`at` 是 4 字节位移字段在指令里的偏移
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reloc {
    pub at: u32,
    pub kind: RelocKind,
    /// `kind == Line` 时是目标 IR 行号，其它类型不用
    pub target: u32,
}

/// 前言：保存被调用者寄存器 + 取上下文 + 给 call 腾出 shadow space
///
/// 上下文参数按各平台自己的 ABI 取：Windows x64 在 RCX，SysV（Linux）在 RDI。
/// 0x28 字节的栈余量两边都够用（SysV 只要求 call 前 rsp 16 对齐）。
pub fn prologue() -> Vec<u8> {
    // 只有「第一个参数从哪个寄存器取」不一样，其余编码完全相同
    #[cfg(windows)]
    let ctx = [
        0x48, 0x8B, 0x19, // mov rbx, [rcx]
        0x4C, 0x8B, 0x71, 0x08, // mov r14, [rcx+8]
        0x4C, 0x8B, 0x61, 0x10, // mov r12, [rcx+16]
        0x4C, 0x8B, 0x69, 0x18, // mov r13, [rcx+24]
    ];
    #[cfg(not(windows))]
    let ctx = [
        0x48, 0x8B, 0x1F, // mov rbx, [rdi]
        0x4C, 0x8B, 0x77, 0x08, // mov r14, [rdi+8]
        0x4C, 0x8B, 0x67, 0x10, // mov r12, [rdi+16]
        0x4C, 0x8B, 0x6F, 0x18, // mov r13, [rdi+24]
    ];

    let mut v = vec![
        0x53, // push rbx
        0x41, 0x54, // push r12
        0x41, 0x55, // push r13
        0x41, 0x56, // push r14
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
    ];
    v.extend_from_slice(&ctx);
    v
}

/// 尾声：恢复栈与寄存器，返回 0
pub fn epilogue() -> Vec<u8> {
    vec![
        0x48, 0x83, 0xC4, 0x28, // add rsp, 0x28
        0x41, 0x5E, // pop r14
        0x41, 0x5D, // pop r13
        0x41, 0x5C, // pop r12
        0x5B, // pop rbx
        0x31, 0xC0, // xor eax, eax
        0xC3, // ret
    ]
}

/// 把 IR 指令表逐条汇编成一条一段的机器码（不含前言/尾声，跳转先留 0）
pub fn assemble_chunks(ops: &[Op]) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::with_capacity(ops.len());

    for (i, op) in ops.iter().enumerate() {
        let mut v: Vec<u8> = Vec::with_capacity(16);
        let mut relocs: Vec<Reloc> = Vec::new();

        match *op {
            Op::Add { off, delta } => add_cell(&mut v, off, delta),
            Op::Sub { off, delta } => sub_cell(&mut v, off, delta),
            Op::Mul { off, k } => {
                movzx_eax_cell(&mut v, off);
                v.extend_from_slice(&[0x69, 0xC0]); // imul eax, eax, imm32
                i32le(&mut v, k as i32);
                store_al_cell(&mut v, off);
            }
            Op::Div { off, k } => {
                movzx_eax_cell(&mut v, off);
                v.extend_from_slice(&[0x31, 0xD2]); // xor edx, edx
                v.push(0xB9); // mov ecx, imm32
                i32le(&mut v, k as i32);
                v.extend_from_slice(&[0xF7, 0xF1]); // div ecx
                store_al_cell(&mut v, off);
            }
            Op::Print { off } => {
                movzx_ecx_cell(&mut v, off);
                call_rel32(&mut v, &mut relocs, RelocKind::Putchar);
            }
            Op::Read { off } => {
                call_rel32(&mut v, &mut relocs, RelocKind::Getchar);
                store_al_cell(&mut v, off);
            }
            Op::ReadReg { idx } => {
                call_rel32(&mut v, &mut relocs, RelocKind::Getchar);
                store_al_tmp(&mut v, idx);
            }
            Op::RegAdd { dst, src } => {
                load_al_tmp(&mut v, src);
                add_tmp_al(&mut v, dst);
            }
            Op::RegSub { dst, src } => {
                load_al_tmp(&mut v, src);
                sub_tmp_al(&mut v, dst);
            }
            Op::RegMul { dst, src } => {
                movzx_eax_tmp(&mut v, dst);
                movzx_ecx_tmp(&mut v, src);
                v.extend_from_slice(&[0x0F, 0xAF, 0xC1]); // imul eax, ecx
                store_al_tmp(&mut v, dst);
            }
            Op::RegDiv { dst, src } => {
                movzx_eax_tmp(&mut v, dst);
                movzx_ecx_tmp(&mut v, src);
                v.extend_from_slice(&[0x31, 0xD2]); // xor edx, edx
                v.extend_from_slice(&[0x85, 0xC9]); // test ecx, ecx
                v.extend_from_slice(&[0x74, 0x04]); // jz  +4  → 除数 0 时结果取 0
                v.extend_from_slice(&[0xF7, 0xF1]); // div ecx
                v.extend_from_slice(&[0xEB, 0x02]); // jmp +2  → 存回
                v.extend_from_slice(&[0x31, 0xC0]); // xor eax, eax
                store_al_tmp(&mut v, dst);
            }
            Op::StoreReg { off, idx } => {
                load_al_tmp(&mut v, idx);
                store_al_cell(&mut v, off);
            }
            Op::Jz { off, target } | Op::Jnz { off, target } => {
                cmp_cell_zero(&mut v, off);
                v.push(0x0F);
                v.push(if matches!(op, Op::Jz { .. }) {
                    0x84 // je rel32
                } else {
                    0x85 // jne rel32
                });
                relocs.push(Reloc {
                    at: v.len() as u32,
                    kind: RelocKind::Line,
                    target: target as u32,
                });
                i32le(&mut v, 0);
            }
        }

        out.push(Chunk {
            line: i as u32,
            code: v,
            relocs,
        });
    }

    out
}

/// 一条 `call rel32`，位移先留 0，位置记进 relocs（打包时指向控制台 lib）
fn call_rel32(v: &mut Vec<u8>, relocs: &mut Vec<Reloc>, kind: RelocKind) {
    v.push(0xE8);
    relocs.push(Reloc {
        at: v.len() as u32,
        kind,
        target: 0,
    });
    i32le(v, 0);
}

/// 打包/链接：把一条一段的机器码拼起来，回填所有 rel32 跳转，加上前言与尾声；
/// 用到 `.` / `,` 时再把控制台 lib 接在指令体后面（一起进镜像）
pub fn link(chunks: &[Chunk], total_lines: usize) -> Asm {
    let (put, get) = host_hooks();
    link_with(chunks, total_lines, put, get)
}

/// 同上，但 I/O 函数由调用方指定（测试里用假的控制台）
pub fn link_with(chunks: &[Chunk], total_lines: usize, putchar: usize, getchar: usize) -> Asm {
    let pro = prologue();
    let epi = epilogue();

    let mut code: Vec<u8> = Vec::with_capacity(pro.len() + chunks.len() * 12 + epi.len());
    code.extend_from_slice(&pro);

    // 行号 -> 代码偏移；没有指令的行（理论上不存在）指向指令体末尾
    let mut line_off = vec![0usize; total_lines + 1];
    let mut lines = vec![0usize; chunks.len() + 1];
    for (i, c) in chunks.iter().enumerate() {
        lines[i] = code.len();
        if (c.line as usize) <= total_lines {
            line_off[c.line as usize] = code.len();
        }
        code.extend_from_slice(&c.code);
    }
    let body_end = code.len();
    lines[chunks.len()] = body_end;
    for slot in line_off.iter_mut() {
        if *slot == 0 {
            *slot = body_end;
        }
    }
    line_off[total_lines] = body_end;

    // 用到打印/读取就把控制台 lib 接在尾声后面（不能插在指令体和尾声之间：
    // 循环跳出时是直接落到 body_end，也就是尾声的第一条指令）
    code.extend_from_slice(&epi);
    let lib_base = code.len();
    let mut need_put = false;
    let mut need_get = false;
    for c in chunks {
        for r in &c.relocs {
            match r.kind {
                RelocKind::Putchar => need_put = true,
                RelocKind::Getchar => need_get = true,
                RelocKind::Line => {}
            }
        }
    }
    if need_put || need_get {
        let lib = crate::conlib::build(lib_base, putchar, getchar);
        code.extend_from_slice(&lib);
    }

    // 回填：base 是这条指令在整段代码里的起点
    for (i, c) in chunks.iter().enumerate() {
        let base = lines[i];
        for r in &c.relocs {
            let dest = match r.kind {
                RelocKind::Line => line_off[(r.target as usize).min(total_lines)],
                RelocKind::Putchar => lib_base + crate::conlib::THUNK_PUTCHAR,
                RelocKind::Getchar => lib_base + crate::conlib::THUNK_GETCHAR,
            };
            let at = r.at as usize;
            let rel = dest as i32 - (base + at + 4) as i32;
            let p = base + at;
            code[p..p + 4].copy_from_slice(&rel.to_le_bytes());
        }
    }

    Asm { code, lines }
}

/// 一步到位：IR 指令表 -> 可执行机器码
pub fn assemble(ops: &[Op]) -> Asm {
    link(&assemble_chunks(ops), ops.len())
}

/// 一步到位，I/O 由调用方指定
pub fn assemble_with(ops: &[Op], putchar: usize, getchar: usize) -> Asm {
    link_with(&assemble_chunks(ops), ops.len(), putchar, getchar)
}


/// 纸带一共 64 KiB，指针从正中间起步，这样正负偏移都够用
pub const TAPE_BYTES: usize = 65536;
pub const TAPE_BASE: usize = TAPE_BYTES / 2;
/// 临时变量区（`_1` `_2` …），一个变量一个字节
pub const TEMP_BYTES: usize = 4096;

#[cfg(all(windows, target_arch = "x86_64"))]
mod imp {
    use super::{Ctx, TAPE_BASE, TAPE_BYTES, TEMP_BYTES};
    use std::ffi::c_void;

    type Fn0 = unsafe extern "system" fn(*mut Ctx) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(addr: *mut c_void, size: usize, ty: u32) -> i32;
        fn FlushInstructionCache(h: *mut c_void, addr: *const c_void, size: usize) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(h: *mut c_void, name: *const u8) -> *mut c_void;
        fn GetConsoleWindow() -> *mut c_void;
        fn AllocConsole() -> i32;
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn WriteFile(
            h: *mut c_void,
            buf: *const u8,
            n: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn ReadFile(
            h: *mut c_void,
            buf: *mut u8,
            n: u32,
            read: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }

    const MEM_COMMIT_RESERVE: u32 = 0x1000 | 0x2000;
    const PAGE_EXECUTE_READWRITE: u32 = 0x40;
    const MEM_RELEASE: u32 = 0x8000;

    /// STD_INPUT/OUTPUT/ERROR_HANDLE 的伪句柄：NULL 和 -1 都算无效
    const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6; // -10
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12

    fn invalid_handle(h: *mut c_void) -> bool {
        h.is_null() || h as isize == -1
    }

    /// 图形模式没有控制台时开一个，机器码里的 putchar / getchar 才有地方去
    pub fn ensure_console() {
        unsafe {
            if GetConsoleWindow().is_null() {
                AllocConsole();
            }
        }
    }

    /// msvcrt 的 putchar / getchar 地址（保留：部分环境仍想直接用系统 CRT）
    #[allow(dead_code)]
    pub fn msvcrt_hooks() -> Result<(usize, usize), String> {
        let mut wide: Vec<u16> = "msvcrt.dll".encode_utf16().collect();
        wide.push(0);
        unsafe {
            let h = LoadLibraryW(wide.as_ptr());
            if h.is_null() {
                return Err("cannot load msvcrt.dll".to_string());
            }
            let put = GetProcAddress(h, b"putchar\0".as_ptr());
            let get = GetProcAddress(h, b"getchar\0".as_ptr());
            if put.is_null() || get.is_null() {
                return Err("msvcrt has no putchar/getchar".to_string());
            }
            Ok((put as usize, get as usize))
        }
    }

    /// 机器码用的 putchar：**系统原生**控制台 —— 直接 `WriteFile` 到 STD_OUTPUT_HANDLE，
    /// 不经 CRT 的 `FILE*` 缓冲（那套在 GUI 子系统进程里常常没关联到 fd 1）。
    /// 句柄不可用（GUI 子系统且没 `AllocConsole`）时才退回 Rust 的 stdout。
    pub extern "system" fn native_putchar(ch: i32) -> i32 {
        unsafe {
            let b = [ch as u8];
            let mut h = GetStdHandle(STD_OUTPUT_HANDLE);
            if invalid_handle(h) {
                h = GetStdHandle(STD_ERROR_HANDLE);
            }
            let mut written = 0u32;
            let ok = !invalid_handle(h)
                && WriteFile(h, b.as_ptr(), 1, &mut written, std::ptr::null_mut()) != 0
                && written == 1;
            if !ok {
                use std::io::Write;
                let mut o = std::io::stdout();
                let _ = o.write_all(&b);
                let _ = o.flush();
            }
            ch
        }
    }

    /// 机器码用的 getchar：**系统原生**控制台 —— 直接 `ReadFile` 从 STD_INPUT_HANDLE
    /// 读一个字节；读到 EOF 或句柄不可用时退回 Rust 的 stdin，仍然拿不到就返回 -1
    pub extern "system" fn native_getchar() -> i32 {
        unsafe {
            let h = GetStdHandle(STD_INPUT_HANDLE);
            let mut b = [0u8; 1];
            let mut got = 0u32;
            if !invalid_handle(h)
                && ReadFile(h, b.as_mut_ptr(), 1, &mut got, std::ptr::null_mut()) != 0
                && got == 1
            {
                return b[0] as i32;
            }
            use std::io::Read;
            let mut buf = [0u8; 1];
            match std::io::stdin().read(&mut buf) {
                Ok(1) => buf[0] as i32,
                _ => -1,
            }
        }
    }

    /// 用给定的 putchar / getchar 跑一段机器码
    pub fn run_with(code: &[u8], putchar: usize, getchar: usize) -> Result<i32, String> {
        if code.is_empty() {
            return Ok(0);
        }
        let mut tape = vec![0u8; TAPE_BYTES];
        let mut temp = vec![0u8; TEMP_BYTES];
        unsafe {
            let mem = VirtualAlloc(
                std::ptr::null_mut(),
                code.len() + 16,
                MEM_COMMIT_RESERVE,
                PAGE_EXECUTE_READWRITE,
            );
            if mem.is_null() {
                return Err("VirtualAlloc failed".to_string());
            }
            std::ptr::copy_nonoverlapping(code.as_ptr(), mem as *mut u8, code.len());
            FlushInstructionCache(GetCurrentProcess(), mem, code.len());

            let mut ctx = Ctx {
                tape: tape.as_mut_ptr().add(TAPE_BASE),
                temp: temp.as_mut_ptr(),
                putchar,
                getchar,
            };
            let f: Fn0 = std::mem::transmute(mem);
            let rc = f(&mut ctx);
            let _ = VirtualFree(mem, 0, MEM_RELEASE);
            Ok(rc)
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub use imp::{ensure_console, msvcrt_hooks, run_with};

/// Linux（SysV x86-64）后端：镜像用 `mmap` 拿可执行页；控制台 I/O 是**裸系统调用**
/// —— 直接 `write(2)` 到 fd 1、`read(2)` 从 fd 0，不经 libc 的 stdio，也不走 Rust 的
/// `println!`。所以程序在真终端里就往终端写，`< in > out` 就往那两个文件写。
///
/// 两个桩都是现写的机器码，放在一张 RWX 页里（每进程一份，地址与 Windows 那边一样
/// 是打包时刻的地址，所以 `.bfx` 里的槽位只在本次进程内有效）。
#[cfg(all(unix, target_arch = "x86_64"))]
mod imp {
    use super::{Ctx, TAPE_BASE, TAPE_BYTES, TEMP_BYTES};
    use std::ffi::c_void;
    use std::sync::OnceLock;

    type Fn0 = unsafe extern "C" fn(*mut Ctx) -> i32;

    extern "C" {
        fn mmap(
            addr: *mut c_void,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            off: i64,
        ) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
    }

    const PROT_READ: i32 = 0x1;
    const PROT_WRITE: i32 = 0x2;
    const PROT_EXEC: i32 = 0x4;
    const MAP_PRIVATE: i32 = 0x02;
    const MAP_ANONYMOUS: i32 = 0x20;
    const PAGE: usize = 4096;

    /// putchar 桩：字符按镜像的约定从 CL 进来
    ///
    /// ```text
    ///   sub  rsp, 0x10
    ///   mov  [rsp+8], cl          ; 先存起来（syscall 会毁掉 rcx / r11）
    ///   mov  rax, 1               ; SYS_write
    ///   mov  rdi, 1               ; fd 1
    ///   lea  rsi, [rsp+8]
    ///   mov  rdx, 1
    ///   syscall
    ///   movzx eax, byte [rsp+8]
    ///   add  rsp, 0x10
    ///   ret
    /// ```
    const PUT_STUB: &[u8] = &[
        0x48, 0x83, 0xEC, 0x10, //
        0x88, 0x4C, 0x24, 0x08, //
        0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, //
        0x48, 0xC7, 0xC7, 0x01, 0x00, 0x00, 0x00, //
        0x48, 0x8D, 0x74, 0x24, 0x08, //
        0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00, //
        0x0F, 0x05, //
        0x0F, 0xB6, 0x44, 0x24, 0x08, //
        0x48, 0x83, 0xC4, 0x10, //
        0xC3,
    ];

    /// getchar 桩：读到 1 字节就返回它，EOF / 出错返回 -1
    ///
    /// ```text
    ///   sub  rsp, 0x10
    ///   xor  eax, eax             ; SYS_read
    ///   xor  edi, edi             ; fd 0
    ///   lea  rsi, [rsp+8]
    ///   mov  rdx, 1
    ///   syscall
    ///   test rax, rax
    ///   jle  -> eof               ; 0 = EOF，负数 = -errno（EINTR 也按 EOF 处理）
    ///   movzx eax, byte [rsp+8]
    ///   ...
    /// ```
    const GET_STUB: &[u8] = &[
        0x48, 0x83, 0xEC, 0x10, //
        0x31, 0xC0, //
        0x31, 0xFF, //
        0x48, 0x8D, 0x74, 0x24, 0x08, //
        0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00, //
        0x0F, 0x05, //
        0x48, 0x85, 0xC0, //
        0x7E, 0x0A, // jle -> mov eax, -1
        0x0F, 0xB6, 0x44, 0x24, 0x08, //
        0x48, 0x83, 0xC4, 0x10, //
        0xC3, //
        0xB8, 0xFF, 0xFF, 0xFF, 0xFF, // mov eax, -1
        0x48, 0x83, 0xC4, 0x10, //
        0xC3,
    ];

    fn map_rwx(len: usize) -> Option<*mut u8> {
        unsafe {
            let p = mmap(
                std::ptr::null_mut(),
                len,
                PROT_READ | PROT_WRITE | PROT_EXEC,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            );
            if p as isize == -1 {
                None
            } else {
                Some(p as *mut u8)
            }
        }
    }

    static HOOKS: OnceLock<(usize, usize)> = OnceLock::new();

    /// 两个系统调用桩的地址（每进程只造一次）
    pub fn hooks() -> (usize, usize) {
        *HOOKS.get_or_init(|| {
            let page = map_rwx(PAGE).expect("mmap for console hooks failed");
            unsafe {
                std::ptr::copy_nonoverlapping(PUT_STUB.as_ptr(), page, PUT_STUB.len());
                std::ptr::copy_nonoverlapping(GET_STUB.as_ptr(), page.add(64), GET_STUB.len());
            }
            (page as usize, page as usize + 64)
        })
    }

    /// Linux 上不需要「开控制台」：进程本来就有 fd 0/1
    pub fn ensure_console() {}

    /// 用给定的 putchar / getchar 跑一段机器码（`mmap` 出可执行页，跑完就 `munmap`）
    pub fn run_with(code: &[u8], putchar: usize, getchar: usize) -> Result<i32, String> {
        if code.is_empty() {
            return Ok(0);
        }
        let mut tape = vec![0u8; TAPE_BYTES];
        let mut temp = vec![0u8; TEMP_BYTES];
        let len = code.len() + 16;
        let page = map_rwx(len).ok_or_else(|| "mmap failed".to_string())?;
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
            let mut ctx = Ctx {
                tape: tape.as_mut_ptr().add(TAPE_BASE),
                temp: temp.as_mut_ptr(),
                putchar,
                getchar,
            };
            let f: Fn0 = std::mem::transmute(page as *const ());
            let rc = f(&mut ctx);
            let _ = munmap(page as *mut c_void, len);
            Ok(rc)
        }
    }

    /// 把任意函数包成「参数从 ECX 进来」的桩，对齐镜像的调用约定
    /// （`call __bf_putchar` 前 EDX 里放的是偏移、ECX 里放的是字符）
    pub fn hook_from_sysv(f: usize) -> usize {
        let page = map_rwx(PAGE).expect("mmap for hook stub failed");
        let stub: [u8; 14] = [
            0x89, 0xCF, // mov edi, ecx
            0x48, 0xB8, // mov rax, imm64
            0, 0, 0, 0, 0, 0, 0, 0, // 目标地址（下面填）
            0xFF, 0xE0, // jmp rax
        ];
        unsafe {
            std::ptr::copy_nonoverlapping(stub.as_ptr(), page, stub.len());
            std::ptr::copy_nonoverlapping(
                (f as u64).to_le_bytes().as_ptr(),
                page.add(4),
                8,
            );
        }
        page as usize
    }

    /// 无参版本（getchar）
    pub fn hook_from_sysv0(f: usize) -> usize {
        let page = map_rwx(PAGE).expect("mmap for hook stub failed");
        let stub: [u8; 12] = [
            0x48, 0xB8, // mov rax, imm64
            0, 0, 0, 0, 0, 0, 0, 0,
            0xFF, 0xE0, // jmp rax
        ];
        unsafe {
            std::ptr::copy_nonoverlapping(stub.as_ptr(), page, stub.len());
            std::ptr::copy_nonoverlapping((f as u64).to_le_bytes().as_ptr(), page.add(2), 8);
        }
        page as usize
    }
}

#[cfg(all(unix, target_arch = "x86_64"))]
pub use imp::{ensure_console, hook_from_sysv, hook_from_sysv0, run_with};

/// Windows 上 `extern "system"` 就是 Win64 调用约定，参数本来就在 ECX，不用包
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn hook_from_sysv(f: usize) -> usize {
    f
}
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn hook_from_sysv0(f: usize) -> usize {
    f
}

/// 承载进程提供给镜像的控制台 I/O 函数地址（控制台 lib 的两个槽）。
/// 实现走 Windows 原生控制台 API（GetStdHandle + WriteFile/ReadFile），
/// 不经过 CRT 的 FILE* 缓冲，也不依赖 Rust 的 println 通路。
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn host_hooks() -> (usize, usize) {
    (
        imp::native_putchar as *const () as usize,
        imp::native_getchar as *const () as usize,
    )
}

/// Linux 版：两个桩就是裸 `write(2)` / `read(2)` 系统调用
#[cfg(all(unix, target_arch = "x86_64"))]
pub fn host_hooks() -> (usize, usize) {
    imp::hooks()
}

#[cfg(not(all(any(windows, unix), target_arch = "x86_64")))]
pub fn host_hooks() -> (usize, usize) {
    (0, 0)
}

/// 跑到标准输出/标准输入上（控制台模式，或图形模式临时开出来的控制台）
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn run(code: &[u8]) -> Result<i32, String> {
    let (put, get) = host_hooks();
    run_with(code, put, get)
}

/// Linux 上同理，只是宿主桩换成了系统调用
#[cfg(all(unix, target_arch = "x86_64"))]
pub fn run(code: &[u8]) -> Result<i32, String> {
    let (put, get) = host_hooks();
    run_with(code, put, get)
}

#[cfg(not(all(any(windows, unix), target_arch = "x86_64")))]
pub fn run(_code: &[u8]) -> Result<i32, String> {
    Err("machine code backend needs x86-64 (Windows or Linux)".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile;

    #[test]
    fn prologue_and_epilogue_present() {
        let ops = compile(b"+").unwrap();
        let a = assemble(&ops);
        assert_eq!(&a.code[..1], &[0x53]);
        assert_eq!(&a.code[a.code.len() - 1..], &[0xC3]);
    }

    #[test]
    fn jz_targets_the_jnz() {
        // +[>+<-] -> 0 加 1, 1 Jz, 2 加 1(偏移1), 3 减 1, 4 Jnz
        let ops = compile(b"+[>+<-]").unwrap();
        let a = assemble(&ops);
        assert_eq!(ops.len(), 5);
        // Jz 那条：cmp(7 字节) + 0F 84 rel32
        let jz = a.lines[1];
        assert_eq!(a.code[jz + 7], 0x0F);
        assert_eq!(a.code[jz + 8], 0x84);
        let rel = i32::from_le_bytes([
            a.code[jz + 9],
            a.code[jz + 10],
            a.code[jz + 11],
            a.code[jz + 12],
        ]);
        assert_eq!(rel as usize, a.lines[4] - (jz + 13), "je 应当落到 Jnz");
        // Jnz 那条应当跳回 Jz 的下一条
        let jnz = a.lines[4];
        let rel2 = i32::from_le_bytes([
            a.code[jnz + 9],
            a.code[jnz + 10],
            a.code[jnz + 11],
            a.code[jnz + 12],
        ]);
        assert_eq!(rel2 as usize, a.lines[2] - (jnz + 13), "jne 应当回到循环体");
    }

    #[test]
    fn lines_cover_the_whole_body() {
        let ops = compile(b"+++[>++<-]>.+{+},+,").unwrap();
        let a = assemble(&ops);
        assert_eq!(a.lines.len(), ops.len() + 1);
        assert!(a.lines.windows(2).all(|w| w[0] < w[1]));
        // 末尾那一项是「程序末尾」（循环跳出就落到这里），后面是 14 字节尾声，
        // 这段程序有 `,` 和 `.`，尾声后面还跟着 28 字节控制台 lib
        assert_eq!(
            *a.lines.last().unwrap() + 14 + crate::conlib::LIB_BYTES,
            a.code.len()
        );
    }
}

/// 真跑机器码（Windows 与 Linux 的 x86-64 都验证；两边只有宿主桩不同）
#[cfg(all(test, target_arch = "x86_64", any(windows, unix)))]
mod run_tests {
    use super::*;
    use crate::compile;
    use std::sync::Mutex;

    static OUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    /// 测试是并行跑的，输出缓冲区是全局的，所以整段跑机器码期间要独占
    static LOCK: Mutex<()> = Mutex::new(());

    extern "system" fn put(ch: i32) -> i32 {
        OUT.lock().unwrap().push(ch as u8);
        ch
    }
    extern "system" fn get() -> i32 {
        -1
    }

    static IN: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    extern "system" fn get_seq() -> i32 {
        let mut q = IN.lock().unwrap();
        if q.is_empty() {
            -1
        } else {
            q.remove(0)
        }
    }

    /// 把测试自己的假控制台包成镜像能调的桩（Linux 要把 EDI 换到 ECX 那侧）
    fn fake_hooks(put: extern "system" fn(i32) -> i32, get: extern "system" fn() -> i32) -> (usize, usize) {
        (
            hook_from_sysv(put as *const () as usize),
            hook_from_sysv0(get as *const () as usize),
        )
    }

    fn run_bf(src: &[u8]) -> Vec<u8> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        OUT.lock().unwrap().clear();
        let ops = compile(src).unwrap();
        // 控制台 lib 的槽里填测试自己的假控制台，别往真 stdout 写
        let (p, g) = fake_hooks(put, get);
        let a = assemble_with(&ops, p, g);
        run_with(&a.code, p, g).unwrap();
        let got = OUT.lock().unwrap().clone();
        got
    }

    /// 喂一段输入（每个元素是 getchar 的返回值）再跑
    fn run_bf_with_input(src: &[u8], input: &[i32]) -> Vec<u8> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        OUT.lock().unwrap().clear();
        *IN.lock().unwrap() = input.to_vec();
        let ops = compile(src).unwrap();
        let (p, g) = fake_hooks(put, get_seq);
        let a = assemble_with(&ops, p, g);
        run_with(&a.code, p, g).unwrap();
        let got = OUT.lock().unwrap().clone();
        IN.lock().unwrap().clear();
        got
    }

    #[test]
    fn prints_hello_cell() {
        // 重复累加到 72 再打印 = 'H'
        let src = b"++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++++.";
        assert_eq!(run_bf(src), b"H");
    }

    #[test]
    fn loop_copy_runs() {
        // 2 -> 移动复制到下一格，打印两格
        assert_eq!(run_bf(b"++[>+<-]>."), b"\x02");
    }

    #[test]
    fn if_and_count_blocks_run() {
        // { } 条件块：格子 3 不为 0，打一次 3
        assert_eq!(run_bf(b"+++{.}"), &[3]);
        // ( ) 计数循环：3 次，每次「打印当前值再减 1」
        assert_eq!(run_bf(b"+++(.)"), &[3, 2, 1]);
    }

    #[test]
    fn mul_div_nargs_run() {
        // 6*7/2 = 21，再 +1 得到 22
        assert_eq!(run_bf(b"+6*7/2+1."), &[22]);
        // -1+ 不再合并：65-1+1 = 65
        assert_eq!(run_bf(b"+65-1+1."), b"A");
    }

    #[test]
    fn input_sum_uses_temporaries() {
        // ,+, 的临时变量路径：没有输入时 getchar 返回 -1，和是 -2 & 0xFF = 254
        assert_eq!(run_bf(b",+,."), &[254]);
    }

    #[test]
    fn input_operators_run() {
        // 3 + 4 = 7
        assert_eq!(run_bf_with_input(b",+,.", &[3, 4]), &[7]);
        // 9 - 4 = 5
        assert_eq!(run_bf_with_input(b",-,.", &[9, 4]), &[5]);
        // 4 - 9 = -5 & 0xFF = 251
        assert_eq!(run_bf_with_input(b",-,.", &[4, 9]), &[251]);
        // 3 * 4 = 12
        assert_eq!(run_bf_with_input(b",*,.", &[3, 4]), &[12]);
        // 200 * 3 = 600 & 0xFF = 88
        assert_eq!(run_bf_with_input(b",*,.", &[200, 3]), &[88]);
        // 9 / 4 = 2（向下取整）
        assert_eq!(run_bf_with_input(b",/,.", &[9, 4]), &[2]);
        // 除数为 0：结果取 0，不炸 #DE
        assert_eq!(run_bf_with_input(b",/,.", &[9, 0]), &[0]);
        // 结果照旧落在累计偏移那一格
        assert_eq!(run_bf_with_input(b">,-,<.", &[8, 3]), &[0]);
        assert_eq!(run_bf_with_input(b">,-,.", &[8, 3]), &[5]);
    }
}
