//! bfc —— BF-IR 的主程序
//!
//! 一个 exe 两种形态：
//!   * 双击（无参数）      → 图形模式
//!   * 命令行带参数        → 控制台模式（图形界面不出现）

#![cfg_attr(windows, windows_subsystem = "windows")]

mod cli;
#[cfg(windows)]
mod gui;
mod lang;

fn main() {
    lang::init();

    let args: Vec<String> = std::env::args().skip(1).collect();

    // 无参数 = 双击启动 → 图形模式
    if args.is_empty() {
        open_gui();
    }

    // 显式要求图形模式
    if args[0] == "--gui" {
        open_gui();
    }

    #[cfg(windows)]
    attach_parent_console();

    std::process::exit(cli::main(&args));
}

/// GUI 子系统的 exe 被 cmd 启动时不会自动挂到父控制台，
/// 此时 println! 写的是一个「字符设备但没挂上控制台」的句柄，输出直接丢掉，
/// 表现就是 cmd 里跑 BFText.exe 一个字都不显示。
///
/// 这里主动 AttachConsole(父进程) 并把 stdout/stderr 重定向到 CONOUT$。
/// 如果标准输出本来就是文件或管道（PowerShell 捕获、`>` 重定向、`| more`），
/// 那它工作正常，保持不动，免得把输出从管道里抢走。
#[cfg(windows)]
fn attach_parent_console() {
    use std::ffi::c_void;
    use std::ptr;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(nStdHandle: u32) -> *mut c_void;
        fn SetStdHandle(nStdHandle: u32, hHandle: *mut c_void) -> i32;
        fn GetFileType(hFile: *mut c_void) -> u32;
        fn GetConsoleMode(hConsoleHandle: *mut c_void, lpMode: *mut u32) -> i32;
        fn AttachConsole(dwProcessId: u32) -> i32;
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *mut c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: *mut c_void,
        ) -> *mut c_void;
    }

    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12
    const FILE_TYPE_DISK: u32 = 1;
    const FILE_TYPE_CHAR: u32 = 2;
    const FILE_TYPE_PIPE: u32 = 3;
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const OPEN_EXISTING: u32 = 3;

    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        let ftype = GetFileType(out);

        // 重定向到文件或管道：本来就能写，不动它
        if ftype == FILE_TYPE_DISK || ftype == FILE_TYPE_PIPE {
            return;
        }

        // 字符设备且已经挂在控制台上：也正常
        if ftype == FILE_TYPE_CHAR {
            let mut mode: u32 = 0;
            if GetConsoleMode(out, &mut mode) != 0 {
                return;
            }
        }

        // 剩下的情况就是「GUI 子系统 + 父进程有控制台但没挂上」
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }

        let name: Vec<u16> = "CONOUT$".encode_utf16().chain(std::iter::once(0)).collect();
        let con = CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null_mut(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        );
        if !con.is_null() && con as isize != -1 {
            SetStdHandle(STD_OUTPUT_HANDLE, con);
            SetStdHandle(STD_ERROR_HANDLE, con);
        }
    }
}

fn open_gui() -> ! {
    #[cfg(windows)]
    {
        std::process::exit(gui::start());
    }
    #[cfg(not(windows))]
    {
        eprintln!("the GUI is not available on this platform, see --help for the command line");
        std::process::exit(2);
    }
}
