//! 控制台模式：默认输出 IR；--run 生成机器码并执行，--mc 另存机器码。文案全部来自 lang\<语言>.lerf
//!
//! 输出统一走 `out()` / `err()`：下游把管道关掉时（`BFText.exe --help | head`）
//! 写失败会被忽略，不会像 `println!` 那样直接 panic。

use std::fs;
use std::io::Write;

use crate::lang;
use bf_ir::{compile, mc, to_ir_text, VERSION};

/// 一行标准输出，忽略写失败（管道已关闭等）
fn out(line: &str) {
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{line}");
}

/// 原样输出，不加换行
fn out_raw(s: &str) {
    let mut o = std::io::stdout();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

/// 一行标准错误，忽略写失败
fn err(line: &str) {
    let mut e = std::io::stderr();
    let _ = writeln!(e, "{line}");
}

/// 取自身文件名，保证帮助里显示的就是用户实际敲的那个名字
fn prog_name() -> String {
    std::env::args()
        .next()
        .and_then(|p| {
            std::path::Path::new(&p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "BFText.exe".to_string())
}

pub fn help() {
    let p = prog_name();
    out(&lang::fmt(100, &[VERSION]));
    out("");
    out(&lang::t(101));
    for id in 102..=108 {
        out(&lang::fmt(id, &[&p]));
    }
    out(&lang::fmt(97, &[&p]));
    out(&lang::fmt(98, &[&p]));
    out("");
    out(&lang::t(109));
    out(&lang::t(110));
    out(&lang::t(111));
}

/// 返回进程退出码
pub fn main(args: &[String]) -> i32 {
    let mut out_path: Option<String> = None;
    let mut mc_path: Option<String> = None;
    let mut check_only = false;
    let mut run_it = false;
    let mut file: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                help();
                return 0;
            }
            "-V" | "--version" => {
                out(&format!("BF-IR {VERSION}"));
                return 0;
            }
            "--check" => check_only = true,
            "--run" => run_it = true,
            "--mc" => {
                i += 1;
                match args.get(i) {
                    Some(v) => mc_path = Some(v.clone()),
                    None => {
                        err(&lang::t(112));
                        return 2;
                    }
                }
            }
            // 兼容旧参数：现在默认行为就是输出 IR
            "-i" | "--emit-ir" => {}
            "-o" | "--out" => {
                i += 1;
                match args.get(i) {
                    Some(v) => out_path = Some(v.clone()),
                    None => {
                        err(&lang::t(112));
                        return 2;
                    }
                }
            }
            s if s.starts_with('-') && s != "-" => {
                err(&lang::fmt(113, &[s]));
                return 2;
            }
            s => {
                if file.is_some() {
                    err(&lang::t(114));
                    return 2;
                }
                file = Some(s.to_string());
            }
        }
        i += 1;
    }

    let Some(path) = file else {
        err(&lang::t(115));
        return 2;
    };

    let src = match fs::read(&path) {
        Ok(s) => s,
        Err(e) => {
            err(&lang::fmt(116, &[&e.to_string()]));
            return 1;
        }
    };

    let ops = match compile(&src) {
        Ok(o) => o,
        Err(e) => {
            err(&lang::fmt(117, &[&e]));
            return 1;
        }
    };

    if let Some(p) = out_path {
        if let Err(e) = fs::write(&p, to_ir_text(&ops)) {
            err(&lang::fmt(118, &[&e.to_string()]));
            return 1;
        }
        err(&lang::fmt(119, &[&p, &ops.len().to_string()]));
        return 0;
    }

    if check_only {
        out(&lang::fmt(120, &[&ops.len().to_string()]));
        return 0;
    }

    // 机器码：--mc 写文件，--run 执行（可同时用）
    if mc_path.is_some() || run_it {
        let asm = mc::assemble(&ops);

        if let Some(p) = &mc_path {
            if let Err(e) = fs::write(p, &asm.code) {
                err(&lang::fmt(122, &[&e.to_string()]));
                return 1;
            }
            err(&lang::fmt(121, &[p, &asm.code.len().to_string()]));
        }

        if run_it {
            mc::ensure_console();
            if let Err(e) = mc::run(&asm.code) {
                err(&lang::fmt(123, &[&e]));
                return 1;
            }
            return 0;
        }
        return 0;
    }

    out_raw(&to_ir_text(&ops));
    0
}
