//! 目标文件与打包（链接）器。
//!
//! 流水线被切成三段，中间产物全部落在磁盘上：
//!
//! ```text
//!   .bf  --BF-IR.dll-->  IR 文本(.pic)  --IRMC.dll-->  .bfo 目标文件  --MCRT.dll-->  .bfx 可执行镜像
//! ```
//!
//! 一个 `.bfo` 对应**一条** IR 指令：正文是这条指令编出来的机器码，
//! 外加这张表里所有待重定位的位置（跳转的目标行号）。
//! 打包器（`pack`）把一堆 `.bfo` 按行号拼起来、回填 rel32、补上前言尾声，
//! 得到可以直接映射执行的 `.bfx`。
//!
//! ## `.bfo` 布局（小端）
//!
//! ```text
//!   magic  "BFO2"            4 字节
//!   line            u32      这条目标文件对应第几条 IR
//!   code_len        u32
//!   reloc_count     u32
//!   code            code_len 字节
//!   relocs          reloc_count × { u32 at; u32 target; u8 kind }
//!                            kind: 0 = 跳到第 target 条 IR
//!                                  1 = call 控制台 lib 的 putchar
//!                                  2 = call 控制台 lib 的 getchar
//! ```
//!
//! ## `.bfx` 布局（小端）
//!
//! ```text
//!   magic  "BFX1"            4 字节
//!   total_lines     u32      程序一共多少条 IR
//!   code_len        u32
//!   code            code_len 字节（已重定位，可直接执行）
//!                            程序里有 . 或 , 时，指令体后面接着控制台 lib
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use crate::mc::{self, Chunk, Reloc, RelocKind};

const OBJ_MAGIC: &[u8; 4] = b"BFO2";
const OBJ_MAGIC_V1: &[u8; 4] = b"BFO1";
const IMG_MAGIC: &[u8; 4] = b"BFX1";

const RELOC_SIZE: usize = 9;

fn kind_to_byte(k: RelocKind) -> u8 {
    match k {
        RelocKind::Line => 0,
        RelocKind::Putchar => 1,
        RelocKind::Getchar => 2,
    }
}

fn byte_to_kind(b: u8) -> Result<RelocKind, String> {
    match b {
        0 => Ok(RelocKind::Line),
        1 => Ok(RelocKind::Putchar),
        2 => Ok(RelocKind::Getchar),
        _ => Err(format!("不认识的重定位类型: {b}")),
    }
}

fn rd_u32(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format!("目标文件被截断（需要第 {at} 字节之后的 4 字节）"))
}

// ---- 单个目标文件 ----

pub fn encode(ch: &Chunk) -> Vec<u8> {
    let mut v = Vec::with_capacity(16 + ch.code.len() + ch.relocs.len() * RELOC_SIZE);
    v.extend_from_slice(OBJ_MAGIC);
    v.extend_from_slice(&ch.line.to_le_bytes());
    v.extend_from_slice(&(ch.code.len() as u32).to_le_bytes());
    v.extend_from_slice(&(ch.relocs.len() as u32).to_le_bytes());
    v.extend_from_slice(&ch.code);
    for r in &ch.relocs {
        v.extend_from_slice(&r.at.to_le_bytes());
        v.extend_from_slice(&r.target.to_le_bytes());
        v.push(kind_to_byte(r.kind));
    }
    v
}

pub fn decode(b: &[u8]) -> Result<Chunk, String> {
    if b.len() < 16 || &b[0..4] != OBJ_MAGIC {
        if b.len() >= 4 && &b[0..4] == OBJ_MAGIC_V1 {
            return Err("这是旧版 BFO1 目标文件，请重新汇编（Assemble）".to_string());
        }
        return Err("不是目标文件（magic 不是 BFO2）".to_string());
    }
    let line = rd_u32(b, 4)?;
    let code_len = rd_u32(b, 8)? as usize;
    let reloc_count = rd_u32(b, 12)? as usize;

    let code_at = 16;
    let code_end = code_at + code_len;
    if b.len() < code_end + reloc_count * RELOC_SIZE {
        return Err(format!("目标文件被截断（第 {line} 条）"));
    }
    let code = b[code_at..code_end].to_vec();

    let mut relocs = Vec::with_capacity(reloc_count);
    for i in 0..reloc_count {
        let at = rd_u32(b, code_end + i * RELOC_SIZE)?;
        let target = rd_u32(b, code_end + i * RELOC_SIZE + 4)?;
        let kind = byte_to_kind(b[code_end + i * RELOC_SIZE + 8])?;
        relocs.push(Reloc { at, kind, target });
    }

    Ok(Chunk {
        line,
        code,
        relocs,
    })
}

fn obj_name(line: u32) -> String {
    format!("{line:04}.bfo")
}

// ---- 目录：一堆目标文件 ----

/// 把每条指令写成一个目标文件，返回写了多少个
pub fn emit_dir(chunks: &[Chunk], dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(dir).map_err(|e| format!("建目录失败: {e}"))?;
    for ch in chunks {
        let p = dir.join(obj_name(ch.line));
        fs::write(&p, encode(ch)).map_err(|e| format!("写 {} 失败: {e}", p.display()))?;
    }
    Ok(chunks.len())
}

/// 读回一个目录里的全部目标文件（按行号排序，要求行号连续从 0 开始）
pub fn read_dir(dir: &Path) -> Result<Vec<Chunk>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("读目录 {} 失败: {e}", dir.display()))?;

    let mut paths: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.extension()
                .map(|x| x.eq_ignore_ascii_case("bfo"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();

    if paths.is_empty() {
        return Err(format!("目录里没有 .bfo 目标文件: {}", dir.display()));
    }

    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        let b = fs::read(&p).map_err(|e| format!("读 {} 失败: {e}", p.display()))?;
        let ch = decode(&b).map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(ch);
    }
    out.sort_by_key(|c| c.line);

    for (i, c) in out.iter().enumerate() {
        if c.line as usize != i {
            return Err(format!(
                "目标文件行号不连续：第 {i} 个的 line 是 {}（可能删过文件）",
                c.line
            ));
        }
    }

    Ok(out)
}

/// 打包：目标文件 -> 可直接执行的镜像字节（`.bfx` 内容）
pub fn pack(chunks: &[Chunk], total_lines: usize) -> Vec<u8> {
    let asm = mc::link(chunks, total_lines);

    let mut v = Vec::with_capacity(12 + asm.code.len());
    v.extend_from_slice(IMG_MAGIC);
    v.extend_from_slice(&(total_lines as u32).to_le_bytes());
    v.extend_from_slice(&(asm.code.len() as u32).to_le_bytes());
    v.extend_from_slice(&asm.code);
    v
}

/// 解出镜像里的机器码
pub fn unpack_image(b: &[u8]) -> Result<(usize, Vec<u8>), String> {
    if b.len() < 12 || &b[0..4] != IMG_MAGIC {
        return Err("不是可执行镜像（magic 不是 BFX1）".to_string());
    }
    let total = rd_u32(b, 4)? as usize;
    let code_len = rd_u32(b, 8)? as usize;
    if b.len() < 12 + code_len {
        return Err("镜像被截断".to_string());
    }
    Ok((total, b[12..12 + code_len].to_vec()))
}

/// 一步：目录里的目标文件 -> 镜像字节
pub fn link_dir(dir: &Path) -> Result<Vec<u8>, String> {
    let chunks = read_dir(dir)?;
    let total = chunks.len();
    Ok(pack(&chunks, total))
}

/// 跑一个镜像
pub fn run_image(b: &[u8]) -> Result<i32, String> {
    let (_total, code) = unpack_image(b)?;
    mc::ensure_console();
    mc::run(&code)
}

/// 跑一个 `.bfx` 文件
pub fn run_image_file(path: &Path) -> Result<i32, String> {
    let b = fs::read(path).map_err(|e| format!("读 {} 失败: {e}", path.display()))?;
    run_image(&b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile;

    #[test]
    fn obj_roundtrip() {
        let ops = compile(b"+++[>+++<-]>.").unwrap();
        let chunks = mc::assemble_chunks(&ops);
        for c in &chunks {
            let back = decode(&encode(c)).unwrap();
            assert_eq!(back.line, c.line);
            assert_eq!(back.code, c.code);
            assert_eq!(back.relocs, c.relocs);
        }
    }

    #[test]
    fn obj_layout_numbers() {
        let ch = Chunk {
            line: 7,
            code: vec![1, 2, 3],
            relocs: vec![Reloc {
                at: 1,
                kind: RelocKind::Line,
                target: 4,
            }],
        };
        let b = encode(&ch);
        assert_eq!(&b[0..4], b"BFO2");
        assert_eq!(b.len(), 16 + 3 + RELOC_SIZE);
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 7);
        assert_eq!(b[16 + 3 + 8], 0, "kind 0 = 跳到 IR 行");
    }

    #[test]
    fn old_bfo1_is_rejected_with_hint() {
        let mut b = encode(&Chunk {
            line: 0,
            code: vec![0x90],
            relocs: vec![],
        });
        b[0..4].copy_from_slice(b"BFO1");
        let e = decode(&b).unwrap_err();
        assert!(e.contains("重新汇编"), "实际错误: {e}");
    }

    #[test]
    fn console_lib_goes_into_image_only_when_needed() {
        // 只加减：不该带控制台 lib
        let plain = compile(b"+++>++<-").unwrap();
        let plain_chunks = mc::assemble_chunks(&plain);
        let plain_len: usize = plain_chunks.iter().map(|c| c.code.len()).sum();
        let img = pack(&plain_chunks, plain.len());
        let (_t, code) = unpack_image(&img).unwrap();
        assert_eq!(
            code.len(),
            mc::prologue().len() + plain_len + mc::epilogue().len()
        );

        // 有打印：尾声后面应当多出整段 lib，槽里是宿主地址
        let with_print = compile(b"+.").unwrap();
        let wp_chunks = mc::assemble_chunks(&with_print);
        let wp_len: usize = wp_chunks.iter().map(|c| c.code.len()).sum();
        let lib_at = mc::prologue().len() + wp_len + mc::epilogue().len();
        let img2 = pack(&wp_chunks, with_print.len());
        let (_t2, code2) = unpack_image(&img2).unwrap();
        let (put, get) = mc::host_hooks();
        assert_eq!(lib_at, code2.len() - crate::conlib::LIB_BYTES);
        assert_eq!(&code2[lib_at..lib_at + 2], &[0xFF, 0x25]);
        assert_eq!(
            u64::from_le_bytes(
                code2[lib_at + crate::conlib::SLOT_PUTCHAR..lib_at + crate::conlib::SLOT_PUTCHAR + 8]
                    .try_into()
                    .unwrap()
            ),
            put as u64
        );
        assert_eq!(
            u64::from_le_bytes(
                code2[lib_at + crate::conlib::SLOT_GETCHAR..lib_at + crate::conlib::SLOT_GETCHAR + 8]
                    .try_into()
                    .unwrap()
            ),
            get as u64
        );
    }

    #[test]
    fn pack_equals_direct_assemble() {
        let ops = compile(b"+++[>+++<-]>.>+.").unwrap();
        let a = mc::assemble(&ops);
        let img = pack(&mc::assemble_chunks(&ops), ops.len());
        let (_t, code) = unpack_image(&img).unwrap();
        assert_eq!(code, a.code, "打包结果必须和一步到位的汇编一模一样");
    }

    #[test]
    fn dir_emit_read_link() {
        let dir = std::env::temp_dir().join("bfir_obj_test");
        let _ = fs::remove_dir_all(&dir);

        let ops = compile(b"+++[>+++<-]>.").unwrap();
        let chunks = mc::assemble_chunks(&ops);
        let n = emit_dir(&chunks, &dir).unwrap();
        assert_eq!(n, ops.len());

        let back = read_dir(&dir).unwrap();
        assert_eq!(back.len(), ops.len());

        let img = link_dir(&dir).unwrap();
        let (_t, code) = unpack_image(&img).unwrap();
        assert_eq!(code, mc::assemble(&ops).code);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_missing_line_is_error() {
        let dir = std::env::temp_dir().join("bfir_obj_gap");
        let _ = fs::remove_dir_all(&dir);

        let ops = compile(b"+++.").unwrap();
        emit_dir(&mc::assemble_chunks(&ops), &dir).unwrap();
        fs::remove_file(dir.join("0002.bfo")).unwrap();

        let e = link_dir(&dir).unwrap_err();
        assert!(e.contains("行号不连续"), "实际错误: {e}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_magic_rejected() {
        assert!(decode(b"NOPE").is_err());
        assert!(unpack_image(b"NOPE").is_err());
    }
}
