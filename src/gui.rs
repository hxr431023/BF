//! 图形模式：纯 Win32 原生控件，零第三方依赖。
//!
//! 只做编译：源码 -> 文本 IR，编译结果自动存进 exe 同级的 `IR\` 目录。
//!
//! 布局：
//!   [Compile] [Run] [Clear IR] [Help]
//!   +-----------------------------+
//!   | 源码编辑区（多行）           |
//!   +-----------------------------+
//!   | IR 输出（只读）              |
//!   +-----------------------------+
//!   状态栏

#![allow(non_snake_case)]

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;

use crate::lang;
use bf_ir::{compile, mc, obj, to_ir_text};

type HWND = *mut std::ffi::c_void;
type HINSTANCE = *mut std::ffi::c_void;
type HMENU = *mut std::ffi::c_void;
type HICON = *mut std::ffi::c_void;
type HCURSOR = *mut std::ffi::c_void;
type HBRUSH = *mut std::ffi::c_void;
type HGDIOBJ = *mut std::ffi::c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfnWndProc: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HINSTANCE,
    hIcon: HICON,
    hCursor: HCURSOR,
    hbrBackground: HBRUSH,
    lpszMenuName: *const u16,
    lpszClassName: *const u16,
}

#[repr(C)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wParam: WPARAM,
    lParam: LPARAM,
    time: u32,
    pt: POINT,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SYSTEMTIME {
    wYear: u16,
    wMonth: u16,
    wDayOfWeek: u16,
    wDay: u16,
    wHour: u16,
    wMinute: u16,
    wSecond: u16,
    wMilliseconds: u16,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(lpWndClass: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        dwExStyle: u32,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: u32,
        x: i32,
        y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *mut std::ffi::c_void,
    ) -> HWND;
    fn DefWindowProcW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> i32;
    fn UpdateWindow(hWnd: HWND) -> i32;
    fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: u32, wMsgFilterMax: u32) -> i32;
    fn TranslateMessage(lpMsg: *const MSG) -> i32;
    fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    fn PostQuitMessage(nExitCode: i32);
    fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> i32;
    fn SendMessageW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn GetDlgItem(hDlg: HWND, nIDDlgItem: i32) -> HWND;
    fn GetSystemMetrics(nIndex: i32) -> i32;
    fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    fn SetProcessDPIAware() -> i32;
    fn SetFocus(hWnd: HWND) -> HWND;
    fn MessageBoxW(hWnd: HWND, lpText: *const u16, lpCaption: *const u16, uType: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
    fn GetLocalTime(lpSystemTime: *mut SYSTEMTIME);
    fn SetConsoleTitleW(lpConsoleTitle: *const u16) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(
        cHeight: i32,
        cWidth: i32,
        cEscapement: i32,
        cOrientation: i32,
        cWeight: i32,
        bItalic: u32,
        bUnderline: u32,
        bStrikeOut: u32,
        iCharSet: u32,
        iOutPrecision: u32,
        iClipPrecision: u32,
        iQuality: u32,
        iPitchAndFamily: u32,
        pszFaceName: *const u16,
    ) -> HGDIOBJ;
}

// ---- 控件 ID ----
const ID_EDIT: i32 = 1001;
const ID_OUT: i32 = 1002;
const ID_STATUS: i32 = 1003;
const ID_COMPILE: i32 = 2001;
const ID_CLEAR_IR: i32 = 2002;
const ID_HELP: i32 = 2003;
const ID_ASSEMBLE: i32 = 2005;
const ID_PACK_RUN: i32 = 2006;

// ---- 消息 ----
const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_COMMAND: u32 = 0x0111;
const WM_SETFONT: u32 = 0x0030;

// ---- 样式 ----
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_HSCROLL: u32 = 0x0010_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;

const ES_MULTILINE: u32 = 0x0004;
const ES_AUTOVSCROLL: u32 = 0x0040;
const ES_AUTOHSCROLL: u32 = 0x0080;
const ES_READONLY: u32 = 0x0800;
const ES_WANTRETURN: u32 = 0x1000;

const SW_SHOW: i32 = 5;

const MB_YESNO: u32 = 0x0000_0004;
const MB_ICONQUESTION: u32 = 0x0000_0020;
const MB_ICONINFORMATION: u32 = 0x0000_0040;
const IDYES: i32 = 6;

// ---- 工具函数 ----

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

unsafe fn get_text(h: HWND) -> String {
    let len = GetWindowTextLengthW(h);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), len + 1);
    let n = if n < 0 { 0 } else { n as usize };
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn set_text(h: HWND, s: &str) {
    // Win32 的 EDIT 控件只认 CRLF：单独一个 \n 不会换行，
    // 所以这里统一把 \n 补成 \r\n（已有的 \r\n 不重复补）。
    let mut fixed = String::with_capacity(s.len() + 32);
    let mut prev = '\0';
    for ch in s.chars() {
        if ch == '\n' && prev != '\r' {
            fixed.push('\r');
        }
        fixed.push(ch);
        prev = ch;
    }
    let w = wide(&fixed);
    SetWindowTextW(h, w.as_ptr());
}

// ---- IR 目录 ----

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// exe 所在目录下的 IR 子目录
fn ir_dir() -> PathBuf {
    exe_dir().join("IR")
}

/// exe 所在目录下的 MC 子目录（机器码）
fn mc_dir() -> PathBuf {
    exe_dir().join("MC")
}

/// exe 所在目录下的 OBJ 子目录（目标文件，一条 IR 一个）
fn obj_root() -> PathBuf {
    exe_dir().join("OBJ")
}

fn now_stamp() -> String {
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// 按给定时间戳写文件，同名就加 _2、_3，不覆盖
fn save_with_stamp(dir: PathBuf, stamp: &str, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
    fs::create_dir_all(&dir).ok()?;

    let mut path = dir.join(format!("{stamp}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stamp}_{n}.{ext}"));
        n += 1;
    }

    fs::write(&path, bytes).ok()?;
    Some(path)
}

/// 按给定时间戳取目录（同名加 _2、_3）
fn dir_with_stamp(root: PathBuf, stamp: &str) -> PathBuf {
    let mut path = root.join(stamp);
    let mut n = 2;
    while path.exists() {
        path = root.join(format!("{stamp}_{n}"));
        n += 1;
    }
    path
}

/// 写进指定目录，文件名用时间戳，一路累加不覆盖
fn save_blob(dir: PathBuf, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
    save_with_stamp(dir, &now_stamp(), ext, bytes)
}

/// 把 IR 写进 IR\ 目录
fn save_ir(text: &str) -> Option<PathBuf> {
    save_blob(ir_dir(), "pic", text.as_bytes())
}

/// 把 IR 按指定时间戳写进 IR\ 目录（和这次的目标文件目录同名，方便对照）
fn save_ir_as(stamp: &str, text: &str) -> Option<PathBuf> {
    save_with_stamp(ir_dir(), stamp, "pic", text.as_bytes())
}

// ---- 按钮行为 ----

/// Help：用法说明，文案全部来自 lang\<语言>.lerf
unsafe fn on_help(hwnd: HWND) {
    let mut lines: Vec<String> = Vec::new();
    lines.push(lang::fmt(61, &[bf_ir::VERSION]));
    lines.push(String::new());
    for id in 62..=69 {
        lines.push(lang::t(id));
    }
    lines.push(lang::t(81));
    lines.push(lang::t(83));
    lines.push(lang::t(84));
    lines.push(lang::t(85));
    lines.push(lang::t(86));
    lines.push(lang::t(87));
    lines.push(lang::t(88));
    lines.push(lang::t(91));
    lines.push(String::new());
    lines.push(lang::t(70));
    lines.push(lang::t(71));
    lines.push(lang::t(95));
    lines.push(lang::t(205));
    lines.push(lang::t(206));
    lines.push(String::new());
    lines.push(lang::t(72));
    for id in 73..=76 {
        lines.push(lang::t(id));
    }
    lines.push(lang::fmt(97, &["BFText.exe"]));
    lines.push(lang::fmt(98, &["BFText.exe"]));
    lines.push(String::new());
    lines.push(lang::t(77));
    lines.push(lang::t(78));
    lines.push(lang::t(82));
    lines.push(lang::t(89));
    lines.push(lang::t(90));
    lines.push(lang::t(79));
    lines.push(String::new());
    lines.push(lang::fmt(80, &[lang::code()]));
    let text = lines.join("\n");

    let body = wide(&text);
    let caption = wide(&lang::t(60));
    MessageBoxW(hwnd, body.as_ptr(), caption.as_ptr(), MB_ICONINFORMATION);
}

unsafe fn on_compile(hwnd: HWND) {
    let src = get_text(GetDlgItem(hwnd, ID_EDIT));
    let out = GetDlgItem(hwnd, ID_OUT);
    let status = GetDlgItem(hwnd, ID_STATUS);

    match compile(src.as_bytes()) {
        Ok(ops) => {
            let ir = to_ir_text(&ops);
            set_text(out, &ir);

            match save_ir(&ir) {
                Some(p) => {
                    let name = p
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    set_text(
                        status,
                        &lang::fmt(5, &[&ops.len().to_string(), &name]),
                    );
                }
                None => set_text(
                    status,
                    &lang::fmt(6, &[&ops.len().to_string()]),
                ),
            }
        }
        Err(e) => {
            set_text(out, &format!("{}\n", lang::fmt(8, &[&e])));
            set_text(status, &lang::t(7));
        }
    }
}

/// Assemble：编译 -> 存 IR -> 每条 IR 一个目标文件，写进 OBJ\<时间戳>\
unsafe fn on_assemble(hwnd: HWND) {
    let src = get_text(GetDlgItem(hwnd, ID_EDIT));
    let out = GetDlgItem(hwnd, ID_OUT);
    let status = GetDlgItem(hwnd, ID_STATUS);

    let ops = match compile(src.as_bytes()) {
        Ok(ops) => ops,
        Err(e) => {
            set_text(out, &format!("{}\n", lang::fmt(8, &[&e])));
            set_text(status, &lang::t(7));
            return;
        }
    };

    let ir = to_ir_text(&ops);
    set_text(out, &ir);

    let stamp = now_stamp();
    save_ir_as(&stamp, &ir);
    let dir = dir_with_stamp(obj_root(), &stamp);
    let chunks = mc::assemble_chunks(&ops);

    match obj::emit_dir(&chunks, &dir) {
        Ok(n) => {
            let name = dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            set_text(status, &lang::fmt(203, &[&n.to_string(), &name]));
        }
        Err(e) => set_text(status, &lang::fmt(204, &[&e])),
    }
}

/// Pack & Run：编译 -> 存 IR -> 目标文件 -> 打包成 MC\<时间戳>.bfx -> 执行
unsafe fn on_pack_run(hwnd: HWND) {
    let src = get_text(GetDlgItem(hwnd, ID_EDIT));
    let out = GetDlgItem(hwnd, ID_OUT);
    let status = GetDlgItem(hwnd, ID_STATUS);

    let ops = match compile(src.as_bytes()) {
        Ok(ops) => ops,
        Err(e) => {
            set_text(out, &format!("{}\n", lang::fmt(8, &[&e])));
            set_text(status, &lang::t(7));
            return;
        }
    };

    let ir = to_ir_text(&ops);
    set_text(out, &ir);

    let stamp = now_stamp();
    save_ir_as(&stamp, &ir);

    // 目标文件先落盘（GB 级不存在，一条一条写，出问题哪一条一清二楚）
    let dir = dir_with_stamp(obj_root(), &stamp);
    let chunks = mc::assemble_chunks(&ops);
    if let Err(e) = obj::emit_dir(&chunks, &dir) {
        set_text(status, &lang::fmt(204, &[&e]));
        return;
    }

    // 打包：回填跳转、补前言尾声 -> .bfx
    let img = obj::pack(&chunks, ops.len());
    let saved = save_with_stamp(mc_dir(), &stamp, "bfx", &img);

    mc::ensure_console();
    let title = wide(&lang::t(99));
    SetConsoleTitleW(title.as_ptr());

    match obj::run_image(&img) {
        Ok(_) => match saved {
            Some(p) => {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                set_text(status, &lang::fmt(207, &[&img.len().to_string(), &name]));
            }
            None => set_text(status, &lang::fmt(96, &[&img.len().to_string()])),
        },
        Err(e) => set_text(status, &lang::fmt(94, &[&e])),
    }
}

unsafe fn on_clear_ir(hwnd: HWND) {
    let status = GetDlgItem(hwnd, ID_STATUS);
    let dirs = [ir_dir(), mc_dir(), obj_root()];

    // OBJ\ 下面是「每次汇编一个子目录」，所以要再往里看一层
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in &dirs {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.filter_map(|e| e.ok()) {
                let p = e.path();
                if p.is_file() {
                    files.push(p);
                } else if p.is_dir() && *dir == obj_root() {
                    if let Ok(inner) = fs::read_dir(&p) {
                        files.extend(
                            inner
                                .filter_map(|x| x.ok())
                                .map(|x| x.path())
                                .filter(|x| x.is_file()),
                        );
                    }
                }
            }
        }
    }

    if files.is_empty() {
        set_text(status, &lang::t(11));
        return;
    }

    let question = format!(
        "{}\n\n{}\n{}\n{}",
        lang::fmt(9, &[&files.len().to_string()]),
        dirs[0].display(),
        dirs[1].display(),
        dirs[2].display()
    );
    // 正文文案来自 lerf；按钮文字跟随系统界面语言，不改它
    let text = wide(&question);
    let caption = wide(&lang::t(13));
    let r = MessageBoxW(
        hwnd,
        text.as_ptr(),
        caption.as_ptr(),
        MB_YESNO | MB_ICONQUESTION,
    );
    if r != IDYES {
        set_text(status, &lang::t(12));
        return;
    }

    let mut removed = 0usize;
    for f in &files {
        if fs::remove_file(f).is_ok() {
            removed += 1;
        }
    }
    // 空了就把 OBJ\ 下的子目录一起收掉（只收空的，不动别人的东西）
    if let Ok(rd) = fs::read_dir(obj_root()) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                let _ = fs::remove_dir(&p);
            }
        }
    }
    set_text(status, &lang::fmt(10, &[&removed.to_string()]));
}

// ---- 控件创建 ----

unsafe fn create_children(hwnd: HWND) {
    let hinst = GetModuleHandleW(ptr::null());

    let font_ui = CreateFontW(
        -15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0,
        wide("Segoe UI").as_ptr(),
    );
    let font_mono = CreateFontW(
        -16, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 49,
        wide("Consolas").as_ptr(),
    );

    let btn_class = wide("BUTTON");
    let mk_btn = |text: &str, id: i32, x: i32| -> HWND {
        let t = wide(text);
        CreateWindowExW(
            0,
            btn_class.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            x, 12, 130, 32,
            hwnd,
            id as usize as HMENU,
            hinst,
            ptr::null_mut(),
        )
    };

    let b_compile = mk_btn(&lang::t(1), ID_COMPILE, 15);
    let b_assemble = mk_btn(&lang::t(201), ID_ASSEMBLE, 155);
    let b_pack = mk_btn(&lang::t(202), ID_PACK_RUN, 295);
    let b_clear_ir = mk_btn(&lang::t(2), ID_CLEAR_IR, 435);
    let b_help = mk_btn(&lang::t(3), ID_HELP, 575);
    for b in [b_compile, b_assemble, b_pack, b_clear_ir, b_help] {
        SendMessageW(b, WM_SETFONT, font_ui as usize, 1);
    }

    let edit_class = wide("EDIT");
    let empty = wide("");

    let edit = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        edit_class.as_ptr(),
        empty.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | WS_HSCROLL | WS_BORDER
            | ES_MULTILINE
            | ES_AUTOVSCROLL
            | ES_AUTOHSCROLL
            | ES_WANTRETURN,
        15, 54, 800, 290,
        hwnd,
        ID_EDIT as usize as HMENU,
        hinst,
        ptr::null_mut(),
    );
    SendMessageW(edit, WM_SETFONT, font_mono as usize, 1);

    let out = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        edit_class.as_ptr(),
        empty.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_HSCROLL | WS_BORDER
            | ES_MULTILINE
            | ES_AUTOVSCROLL
            | ES_AUTOHSCROLL
            | ES_READONLY,
        15, 356, 800, 250,
        hwnd,
        ID_OUT as usize as HMENU,
        hinst,
        ptr::null_mut(),
    );
    SendMessageW(out, WM_SETFONT, font_mono as usize, 1);

    let static_class = wide("STATIC");
    let status = CreateWindowExW(
        0,
        static_class.as_ptr(),
        empty.as_ptr(),
        WS_CHILD | WS_VISIBLE,
        15, 614, 800, 22,
        hwnd,
        ID_STATUS as usize as HMENU,
        hinst,
        ptr::null_mut(),
    );
    SendMessageW(status, WM_SETFONT, font_ui as usize, 1);

    // 预填一段能直接出结果的示例：72 个 '+' 加一个 '.'，输出 'H'
    set_text(edit, &format!("{}.", "+".repeat(72)));
    let _ = fs::create_dir_all(ir_dir());
    set_text(status, &lang::t(4));
    SetFocus(edit);
}

// ---- 窗口过程 ----

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_children(hwnd);
            0
        }
        WM_COMMAND => {
            let id = (w & 0xFFFF) as i32;
            match id {
                ID_COMPILE => on_compile(hwnd),
                ID_ASSEMBLE => on_assemble(hwnd),
                ID_PACK_RUN => on_pack_run(hwnd),
                ID_CLEAR_IR => on_clear_ir(hwnd),
                ID_HELP => on_help(hwnd),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

// ---- 入口 ----

pub fn start() -> i32 {
    unsafe {
        SetProcessDPIAware();

        let hinst = GetModuleHandleW(ptr::null());
        let cls_name = wide("BfIrMainWindow");

        let wc = WNDCLASSW {
            style: 0x0003, // CS_HREDRAW | CS_VREDRAW
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: LoadCursorW(ptr::null_mut(), 32512usize as *const u16), // IDC_ARROW
            hbrBackground: 6usize as HBRUSH,                                 // COLOR_WINDOW + 1
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
        };

        if RegisterClassW(&wc) == 0 {
            return 1;
        }

        let title = wide(&lang::t(50));
        let (w, h) = (860, 700);
        let x = (GetSystemMetrics(0) - w) / 2;
        let y = (GetSystemMetrics(1) - h) / 2;

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_CLIPCHILDREN | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            x, y, w, h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );

        if hwnd.is_null() {
            return 1;
        }

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        loop {
            let r = GetMessageW(&mut msg, ptr::null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        msg.wParam as i32
    }
}
