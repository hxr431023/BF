//! LERF 语言文件：所有界面与命令行文案都存在 `lang\<语言>.lerf` 里，用 `lerf.dll` 读。
//!
//! 查找顺序（第一个能加载的生效）：
//!   1. `<exe 目录>\lerf.dll`
//!   2. `<exe 目录>\tools\lerf.dll`
//!   3. `%HDLL%\tools\lerf.dll`
//!
//! 语言文件：`<exe 目录>\lang\<code>.lerf`，`code` 取环境变量 `BFIR_LANG`，默认 `en`。
//! 没有 DLL 或没有语言文件时，回退到本文件末尾 `builtin()` 里的内置英文，程序照常可用。

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;

type LerfLoad = unsafe extern "system" fn(*mut c_void, *const u8) -> i32;
type LerfGet = unsafe extern "system" fn(*mut c_void, *const u8, *mut u8, i32) -> i32;

struct Api {
    get: LerfGet,
}

static API: OnceLock<Option<Api>> = OnceLock::new();
/// 没有 lerf 动态库时，直接按 `<ID>正文<ID/>` 解析出来的表
static TEXT: OnceLock<Option<Vec<(u32, String)>>> = OnceLock::new();
static CODE: OnceLock<String> = OnceLock::new();

/// 载入动态库：Windows 走 LoadLibraryW，Linux 走 dlopen（同一个 `lerf` 库的两种二进制）
#[cfg(windows)]
mod plat {
    use std::ffi::c_void;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lpLibFileName: *const u16) -> *mut c_void;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *mut c_void;
    }

    pub fn open(path: &std::path::Path) -> *mut c_void {
        let s = path.to_string_lossy().into_owned();
        let w: Vec<u16> = OsStr::new(&s).encode_wide().chain(std::iter::once(0)).collect();
        unsafe { LoadLibraryW(w.as_ptr()) }
    }

    pub fn sym(h: *mut c_void, name: &std::ffi::CStr) -> *mut c_void {
        unsafe { GetProcAddress(h, name.as_ptr() as *const u8) }
    }
}

#[cfg(unix)]
mod plat {
    use std::ffi::c_void;

    extern "C" {
        fn dlopen(file: *const i8, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const i8) -> *mut c_void;
    }

    const RTLD_NOW: i32 = 2;

    pub fn open(path: &std::path::Path) -> *mut c_void {
        let mut bytes = path.to_string_lossy().into_owned().into_bytes();
        bytes.push(0);
        unsafe { dlopen(bytes.as_ptr() as *const i8, RTLD_NOW) }
    }

    pub fn sym(h: *mut c_void, name: &std::ffi::CStr) -> *mut c_void {
        unsafe { dlsym(h, name.as_ptr()) }
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 当前语言代码，默认 en
pub fn code() -> &'static str {
    CODE.get().map(|s| s.as_str()).unwrap_or("en")
}

/// 动态库的候选位置（Windows: lerf.dll；Linux: liblerf.so / lerf.so）
#[cfg(windows)]
const LIB_NAMES: &[&str] = &["lerf.dll"];
#[cfg(unix)]
const LIB_NAMES: &[&str] = &["liblerf.so", "lerf.so"];

fn candidate_dlls() -> Vec<PathBuf> {
    let dir = exe_dir();
    let mut list = Vec::new();
    for n in LIB_NAMES {
        list.push(dir.join(n));
        list.push(dir.join("tools").join(n));
    }
    if let Ok(hdll) = std::env::var("HDLL") {
        for n in LIB_NAMES {
            list.push(PathBuf::from(&hdll).join("tools").join(n));
        }
    }
    list
}

unsafe fn load_api() -> Option<Api> {
    let mut module: *mut c_void = ptr::null_mut();
    for p in candidate_dlls() {
        if !p.is_file() {
            continue;
        }
        let h = plat::open(&p);
        if !h.is_null() {
            module = h;
            break;
        }
    }
    if module.is_null() {
        return None;
    }

    let load_p = plat::sym(module, c"lerf_load") as usize;
    let get_p = plat::sym(module, c"lerf_get") as usize;
    if load_p == 0 || get_p == 0 {
        return None;
    }
    let load: LerfLoad = std::mem::transmute(load_p);
    let get: LerfGet = std::mem::transmute(get_p);

    // 载入当前语言文件；失败就再试 en.lerf，还不行就交给内置英文
    let dir = exe_dir().join("lang");
    let mut loaded = false;
    for c in [code(), "en"] {
        let path = dir.join(format!("{c}.lerf"));
        if !path.is_file() {
            continue;
        }
        let mut bytes = path.to_string_lossy().into_owned().into_bytes();
        bytes.push(0);
        if load(ptr::null_mut(), bytes.as_ptr()) == 0 {
            loaded = true;
            break;
        }
    }
    if !loaded {
        return None;
    }

    Some(Api { get })
}

/// 启动时调用一次：定语言、挂 DLL、载入语言文件
pub fn init() {
    let code = std::env::var("BFIR_LANG")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "en".to_string());
    let _ = CODE.set(code);

    let api = unsafe { load_api() };
    if api.is_none() {
        // 没有 lerf 动态库（Linux 上常见）就直接读 `<ID>正文<ID/>` 的文本
        let _ = TEXT.set(load_text());
    }
    let _ = API.set(api);
}

/// 语言文件位置：`<exe 目录>/lang/<code>.lerf`
fn lerf_path(code: &str) -> PathBuf {
    exe_dir().join("lang").join(format!("{code}.lerf"))
}

/// 先试当前语言，再试 en；都没有就返回 None（交给内置英文）
fn load_text() -> Option<Vec<(u32, String)>> {
    for c in [code(), "en"] {
        let p = lerf_path(c);
        if let Ok(bytes) = std::fs::read(&p) {
            if let Some(v) = parse_lerf(&bytes) {
                return Some(v);
            }
        }
    }
    None
}

/// 极简 `.lerf` 解析：一行一条 `<ID>正文<ID/>`，其它行（文件头、注释）忽略
fn parse_lerf(bytes: &[u8]) -> Option<Vec<(u32, String)>> {
    let text = String::from_utf8_lossy(bytes);
    let mut out: Vec<(u32, String)> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if !line.starts_with('<') {
            continue;
        }
        let Some(gt) = line.find('>') else { continue };
        let key = line[1..gt].trim_start_matches('\\').trim();
        let Ok(id) = key.parse::<u32>() else { continue };
        let rest = &line[gt + 1..];
        let close = format!("<{id}/>");
        let Some(end) = rest.rfind(&close) else { continue };
        out.push((id, rest[..end].to_string()));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 取一条文案，未命中或未加载时回退内置英文
pub fn t(id: u32) -> String {
    if let Some(api) = API.get().and_then(|a| a.as_ref()) {
        let key = format!("{id}");
        let mut id_bytes = key.into_bytes();
        id_bytes.push(0);

        let mut buf = vec![0u8; 2048];
        let n = unsafe {
            (api.get)(
                ptr::null_mut(),
                id_bytes.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as i32,
            )
        };
        if n > 0 {
            return String::from_utf8_lossy(&buf[..n as usize]).into_owned();
        }
    }
    if let Some(table) = TEXT.get().and_then(|t| t.as_ref()) {
        if let Some((_, s)) = table.iter().find(|(k, _)| *k == id) {
            if !s.is_empty() {
                return s.clone();
            }
        }
    }
    builtin(id).to_string()
}

/// 取一条文案并把 `{0}` `{1}` … 换成实参
pub fn fmt(id: u32, args: &[&str]) -> String {
    let mut s = t(id);
    for (i, a) in args.iter().enumerate() {
        let pat = format!("{{{i}}}");
        s = s.replace(&pat, a);
    }
    s
}

/// 内置英文兜底：DLL 或语言文件缺失时用这一份
pub fn builtin(id: u32) -> &'static str {
    match id {
        // ---- 图形界面 ----
        1 => "Compile",
        2 => "Clear IR",
        3 => "Help",
        4 => "Ready — Compile, Assemble, or Pack & Run    supports + - > < . , [ ] { } ( ) and n-args",
        92 => "Run",
        99 => "BF-IR — program output",
        201 => "Assemble",
        202 => "Pack && Run",
        203 => "Assemble OK — {0} object file(s) · saved OBJ\\{1}",
        204 => "Assemble failed: {0}",
        205 => "  Assemble: compile, then write one .o object file per IR instruction into OBJ\\<stamp>\\",
        206 => "  Pack & Run: link those object files into MC\\<stamp>.bfx, then run it in a console window",
        207 => "Run OK — {0} byte(s) of image · saved MC\\{1}",
        208 => "Pack failed: {0}",
        5 => "Compile OK — {0} IR instructions · saved IR\\{1}",
        6 => "Compile OK — {0} IR instructions · failed to write into IR\\",
        7 => "Compile failed",
        8 => "ERROR: {0}",
        9 => "Delete {0} file(s) from the IR, OBJ and MC folders?",
        10 => "Deleted {0} file(s) from the IR, OBJ and MC folders",
        11 => "IR, OBJ and MC folders are already empty — nothing to clear",
        12 => "Cancelled",
        13 => "Clear IR / OBJ / MC",
        50 => "BF-IR — Brainfuck → IR Compiler",

        // ---- 帮助窗 ----
        60 => "Help — BF-IR",
        61 => "BF-IR {0} — Brainfuck to IR compiler",
        62 => "Brainfuck's eight instructions, plus two extras of this compiler:",
        63 => "  +   add 1 to the current cell",
        64 => "  -   subtract 1 from the current cell",
        65 => "  >   move one cell right",
        66 => "  <   move one cell left",
        67 => "  .   print the current cell as a character",
        68 => "  ,   read a character into the current cell",
        69 => "  [   if the current cell is 0, jump past the matching ]",
        81 => "  ]   if the current cell is not 0, jump back to the matching [",
        83 => "  { }  if: run the block once when the current cell is not 0",
        84 => "  ( )  count: run the block N times (N = the cell), then clear it",
        85 => "  +n / -n   add or subtract n (n = 1 when omitted)",
        86 => "  *n / /n   multiply / divide this cell by n (8-bit wrap)",
        87 => "  ,N        read N characters, store their sum into this cell",
        88 => "  ,+,  ,-,  ,*,  ,/,   read twice, combine with + - * /, store into this cell",
        91 => "  each + and - is its own instruction, nothing is merged",
        70 => "Compile: IR shown below and saved into the IR folder next to the exe.",
        71 => "Clear IR: deletes the files in the IR, OBJ and MC folders (the folders stay).",
        95 => "Pipeline: Compile (BF→IR) → Assemble (IR→OBJ, one .o per instruction) → Pack & Run (OBJ→MC, then execute).",
        72 => "Command line:",
        73 => "  BFText.exe <file.bf> — compile, IR to stdout",
        74 => "  BFText.exe <file.bf> -o <out.pic> — compile, IR to a file",
        75 => "  BFText.exe <file.bf> --check — syntax check only",
        76 => "  BFText.exe --gui — open this window",
        77 => "IR format: one instruction per line",
        78 => "  +OFF(DELTA)   -OFF(DELTA)   Print(OFF)   Read(OFF)",
        82 => "  Jz(OFF,TARGET)  Jnz(OFF,TARGET)   TARGET = line number",
        89 => "  Mul(OFF,K)   Div(OFF,K)",
        90 => "  Read(_N)   _1 + _2   _1 - _2   _1 * _2   _1 / _2   Store(OFF,_1)   _N = temporaries, not cells",
        79 => "  > and < produce no instruction, they only add to OFF.",
        80 => "Language: {0}   (switch with the BFIR_LANG environment variable)",

        // ---- 命令行 ----
        100 => "BF-IR {0} — Brainfuck to IR compiler",
        101 => "Usage:",
        102 => "  {0}                            no arguments: open the GUI",
        103 => "  {0} <file.bf>                  compile, print IR to stdout",
        104 => "  {0} <file.bf> -o <file.pic>   compile, write IR to a file",
        105 => "  {0} <file.bf> --check          syntax check only, no IR output",
        106 => "  {0} --gui                      force the GUI",
        107 => "  {0} --version                  version",
        108 => "  {0} --help                     this help",
        97 => "  {0} <file.bf> --run   compile, then run",
        98 => "  {0} <file.bf> --mc <f>   write machine code",
        109 => "By default this program only compiles. Add --run to execute, --mc to save machine code.",
        110 => "Supported: + - > < . , [ ] { } ( )  with +N -N *N /N ,N  ,+,  ,-,  ,*,  ,/,",
        111 => "Loops: [ ] while, { } if, ( ) count N — built from Jz / Jnz",
        112 => "-o needs a file path",
        113 => "unknown option: {0}",
        114 => "only one input file at a time",
        115 => "missing input file, see --help",
        116 => "read failed: {0}",
        117 => "compile error: {0}",
        118 => "write failed: {0}",
        119 => "wrote {0} ({1} instructions)",
        120 => "OK — {0} instructions",
        93 => "Run OK — {0} byte(s) of machine code · saved MC\\{1}",
        94 => "Run failed: {0}",
        96 => "Run OK — {0} byte(s) of machine code (MC folder not writable)",
        121 => "wrote {0} ({1} bytes of machine code)",
        122 => "machine-code write failed: {0}",
        123 => "run failed: {0}",

        _ => "",
    }
}
