//! 标准 COFF 目标文件（Windows x64 `.o` / `.obj`）读写。
//!
//! 每个 `.o` 就是**一条** IR 指令编出来的标准 PE/COFF 目标文件：
//! 不是自定义容器，`dumpbin /headers`、`dumpbin /symbols`、`dumpbin /relocations`
//! 都能直接读，`link.exe` 也认。
//!
//! ## 结构
//!
//! ```text
//!   IMAGE_FILE_HEADER   20 字节   Machine = 0x8664 (AMD64)，2 个节
//!   Section 1  .text      40 字节头  这条指令的机器码，CNT_CODE|MEM_EXECUTE|MEM_READ|ALIGN_16
//!   Section 2  .bfmeta    40 字节头  4 字节行号（这条 `.o` 对应第几条 IR）
//!   .text 原始数据
//!   .bfmeta 原始数据
//!   .text 重定位表       每条 10 字节 { VirtualAddress: u32, SymbolTableIndex: u32, Type: u16 }
//!                        Type 一律 IMAGE_REL_AMD64_REL32 (0x0004)
//!   符号表               每条 18 字节，无 aux，StorageClass = EXTERNAL
//!   字符串表             以 u32 长度开头，长名字放这里
//! ```
//!
//! ## 符号约定
//!
//! | 符号名 | 含义 |
//! |---|---|
//! | `bf$NNNN` | 第 NNNN 条 IR 的机器码起点；**本文件把自己定义成 `bf$NNNN`（.text+0）**，重定位按名字引用别人的 `bf$NNNN` |
//! | `__bf_putchar` | 控制台 lib 的打印跳板（未定义外部符号） |
//! | `__bf_getchar` | 控制台 lib 的读入跳板（未定义外部符号） |
//!
//! 跳转目标等于「指令总数」时对应 `bf$NNNN`（NNNN = 总条数），打包器按
//! 「落到指令体末尾」处理，所以它不需要真的有定义。

use crate::mc::{Chunk, Reloc, RelocKind};

/// IMAGE_FILE_HEADER.Machine —— x86-64
pub const MACHINE_AMD64: u16 = 0x8664;
/// IMAGE_REL_AMD64_REL32
pub const REL32: u16 = 0x0004;

const CNT_CODE: u32 = 0x0000_0020;
const CNT_INIT_DATA: u32 = 0x0000_0040;
const MEM_EXECUTE: u32 = 0x2000_0000;
const MEM_READ: u32 = 0x4000_0000;
const ALIGN_16: u32 = 0x0050_0000;

const SYM_CLASS_EXTERNAL: u8 = 2;

const HEADER_LEN: usize = 20;
const SEC_LEN: usize = 40;
const RELOC_LEN: usize = 10;
const SYM_LEN: usize = 18;

const TEXT_SEC: &str = ".text";
const META_SEC: &str = ".bfmeta";
pub const PUTCHAR_SYMBOL: &str = "__bf_putchar";
pub const GETCHAR_SYMBOL: &str = "__bf_getchar";

/// 第 N 条 IR 的符号名：`bf$0007`
pub fn line_symbol(line: u32) -> String {
    format!("bf${line:04}")
}

fn sym_target(name: &str) -> Option<u32> {
    name.strip_prefix("bf$")?.parse::<u32>().ok()
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn u16le(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| format!("目标文件被截断（需要第 {at} 字节之后的 2 字节）"))
}

fn u32le(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format!("目标文件被截断（需要第 {at} 字节之后的 4 字节）"))
}

// ---------------------------------------------------------------- 写

struct StrTab {
    buf: Vec<u8>,
}

impl StrTab {
    fn new() -> Self {
        // 头 4 字节是整张表的长度，最后回填
        StrTab {
            buf: vec![0, 0, 0, 0],
        }
    }

    fn add(&mut self, s: &str) -> u32 {
        let off = self.buf.len() as u32;
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
        off
    }

    fn finish(mut self) -> Vec<u8> {
        let n = self.buf.len() as u32;
        self.buf[0..4].copy_from_slice(&n.to_le_bytes());
        self.buf
    }
}

/// 写一个符号表条目：短名字（≤8 字节）内联，长名字进字符串表
fn push_sym(out: &mut Vec<u8>, strtab: &mut StrTab, name: &str, value: u32, section: i16) {
    let nb = name.as_bytes();
    if nb.len() <= 8 {
        out.extend_from_slice(nb);
        out.extend_from_slice(&[0; 8][..8 - nb.len()]);
    } else {
        out.extend_from_slice(&[0, 0, 0, 0]);
        let off = strtab.add(name);
        out.extend_from_slice(&off.to_le_bytes());
    }
    out.extend_from_slice(&value.to_le_bytes()); // Value
    out.extend_from_slice(&section.to_le_bytes()); // SectionNumber
    out.extend_from_slice(&0u16.to_le_bytes()); // Type
    out.push(SYM_CLASS_EXTERNAL); // StorageClass
    out.push(0); // NumberOfAuxSymbols
}

fn push_sec(
    out: &mut Vec<u8>,
    name: &str,
    size: u32,
    raw: u32,
    reloc: u32,
    nreloc: u16,
    chars: u32,
) {
    let mut nb = [0u8; 8];
    let n = name.as_bytes().len().min(8);
    nb[..n].copy_from_slice(&name.as_bytes()[..n]);
    out.extend_from_slice(&nb);
    out.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize（目标文件里为 0）
    out.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    out.extend_from_slice(&size.to_le_bytes()); // SizeOfRawData
    out.extend_from_slice(&raw.to_le_bytes()); // PointerToRawData
    out.extend_from_slice(&reloc.to_le_bytes()); // PointerToRelocations
    out.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    out.extend_from_slice(&nreloc.to_le_bytes()); // NumberOfRelocations
    out.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    out.extend_from_slice(&chars.to_le_bytes()); // Characteristics
}

/// 一条 IR 指令 -> 一个标准 COFF 目标文件
pub fn encode(ch: &Chunk) -> Vec<u8> {
    let text = &ch.code;
    let meta = ch.line.to_le_bytes();
    let nreloc = ch.relocs.len();

    // 符号 0 = 本条指令自己（定义在 .text+0）；其余是重定位引用的外部符号（去重）
    let mut names: Vec<String> = vec![line_symbol(ch.line)];
    let mut reloc_sym: Vec<u32> = Vec::with_capacity(nreloc);
    for r in &ch.relocs {
        let name = match r.kind {
            RelocKind::Line => line_symbol(r.target),
            RelocKind::Putchar => PUTCHAR_SYMBOL.to_string(),
            RelocKind::Getchar => GETCHAR_SYMBOL.to_string(),
        };
        let idx = match names.iter().position(|n| *n == name) {
            Some(i) => i,
            None => {
                names.push(name);
                names.len() - 1
            }
        };
        reloc_sym.push(idx as u32);
    }

    // 各块在文件里的位置
    let text_raw = HEADER_LEN + 2 * SEC_LEN;
    let meta_raw = align4(text_raw + text.len());
    let reloc_raw = if nreloc == 0 {
        0
    } else {
        align4(meta_raw + meta.len())
    };
    let after_reloc = if nreloc == 0 {
        meta_raw + meta.len()
    } else {
        reloc_raw + nreloc * RELOC_LEN
    };
    let sym_raw = align4(after_reloc);

    let mut out: Vec<u8> = Vec::with_capacity(sym_raw + names.len() * SYM_LEN + 32);

    // ---- IMAGE_FILE_HEADER ----
    out.extend_from_slice(&MACHINE_AMD64.to_le_bytes()); // Machine
    out.extend_from_slice(&2u16.to_le_bytes()); // NumberOfSections
    out.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp（0 = 可重现）
    out.extend_from_slice(&(sym_raw as u32).to_le_bytes()); // PointerToSymbolTable
    out.extend_from_slice(&(names.len() as u32).to_le_bytes()); // NumberOfSymbols
    out.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    out.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // ---- 节头 ----
    push_sec(
        &mut out,
        TEXT_SEC,
        text.len() as u32,
        text_raw as u32,
        reloc_raw as u32,
        nreloc as u16,
        CNT_CODE | MEM_EXECUTE | MEM_READ | ALIGN_16,
    );
    push_sec(
        &mut out,
        META_SEC,
        meta.len() as u32,
        meta_raw as u32,
        0,
        0,
        CNT_INIT_DATA | MEM_READ | ALIGN_16,
    );

    // ---- .text ----
    out.extend_from_slice(text);
    out.resize(meta_raw, 0);
    // ---- .bfmeta ----
    out.extend_from_slice(&meta);
    if nreloc > 0 {
        out.resize(reloc_raw, 0);
        for (i, r) in ch.relocs.iter().enumerate() {
            out.extend_from_slice(&r.at.to_le_bytes()); // VirtualAddress
            out.extend_from_slice(&reloc_sym[i].to_le_bytes()); // SymbolTableIndex
            out.extend_from_slice(&REL32.to_le_bytes()); // Type
        }
    }
    out.resize(sym_raw, 0);

    // ---- 符号表 + 字符串表 ----
    let mut strtab = StrTab::new();
    let mut syms: Vec<u8> = Vec::with_capacity(names.len() * SYM_LEN);
    for (i, n) in names.iter().enumerate() {
        // 自己这个符号有节有地址；被引用的符号是未定义外部符号（节号 0）
        let section: i16 = if i == 0 { 1 } else { 0 };
        push_sym(&mut syms, &mut strtab, n, 0, section);
    }
    out.extend_from_slice(&syms);
    out.extend_from_slice(&strtab.finish());

    out
}

// ---------------------------------------------------------------- 读

/// 一个节头
struct Sec {
    name: String,
    size: usize,
    raw: usize,
    reloc: usize,
    nreloc: usize,
}

/// 标准 COFF 目标文件 -> 一条 IR 指令
pub fn decode(b: &[u8]) -> Result<Chunk, String> {
    // 0.8.0 早期用的是自定义容器，认出来给条明确提示
    if b.len() >= 4 && (&b[0..4] == b"BFO1" || &b[0..4] == b"BFO2") {
        return Err("这是旧版自定义容器（BFO1/BFO2）的目标文件，请重新汇编（Assemble）".to_string());
    }
    if b.len() < HEADER_LEN {
        return Err("不是目标文件（长度不足 COFF 头）".to_string());
    }
    let machine = u16le(b, 0)?;
    if machine != MACHINE_AMD64 {
        return Err(format!(
            "不是 x64 目标文件（Machine = 0x{machine:04X}，应为 0x8664）"
        ));
    }
    let nsec = u16le(b, 2)? as usize;
    let sym_ptr = u32le(b, 8)? as usize;
    let nsym = u32le(b, 12)? as usize;

    // ---- 节头 ----
    let mut secs: Vec<Sec> = Vec::with_capacity(nsec);
    for i in 0..nsec {
        let at = HEADER_LEN + i * SEC_LEN;
        if b.len() < at + SEC_LEN {
            return Err("目标文件被截断（节头不完整）".to_string());
        }
        let mut name = String::from_utf8_lossy(&b[at..at + 8]).to_string();
        if name.as_bytes().first() == Some(&0) {
            // 长节名走字符串表，本项目不会用到
            name = String::new();
        }
        name = name.trim_end_matches('\0').to_string();
        secs.push(Sec {
            name,
            size: u32le(b, at + 16)? as usize,  // SizeOfRawData
            raw: u32le(b, at + 20)? as usize,   // PointerToRawData
            reloc: u32le(b, at + 24)? as usize, // PointerToRelocations
            nreloc: u16le(b, at + 32)? as usize, // NumberOfRelocations
        });
    }

    let text = secs
        .iter()
        .find(|s| s.name == TEXT_SEC)
        .ok_or_else(|| "目标文件里没有 .text 节".to_string())?;
    let meta = secs
        .iter()
        .find(|s| s.name == META_SEC)
        .ok_or_else(|| "目标文件里没有 .bfmeta 节（不是本工具链的目标文件）".to_string())?;

    if text.size == 0 && text.raw == 0 {
        return Err("目标文件 .text 节为空且无数据".to_string());
    }
    if b.len() < text.raw + text.size {
        return Err("目标文件被截断（.text 数据不完整）".to_string());
    }
    if b.len() < meta.raw + meta.size || meta.size < 4 {
        return Err("目标文件被截断（.bfmeta 数据不完整）".to_string());
    }

    let code = b[text.raw..text.raw + text.size].to_vec();
    let line = u32le(b, meta.raw)?;

    // ---- 符号表（含字符串表）----
    let strtab_at = sym_ptr + nsym * SYM_LEN;
    let mut sym_names: Vec<Option<String>> = Vec::with_capacity(nsym);
    for i in 0..nsym {
        let at = sym_ptr + i * SYM_LEN;
        if b.len() < at + SYM_LEN {
            return Err("目标文件被截断（符号表不完整）".to_string());
        }
        let first = &b[at..at + 8];
        let name = if first[0..4] == [0, 0, 0, 0] {
            let off = u32::from_le_bytes([first[4], first[5], first[6], first[7]]) as usize;
            let p = strtab_at + off;
            if off < 4 || b.len() <= p {
                String::new()
            } else {
                let end = b[p..].iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf8_lossy(&b[p..p + end]).to_string()
            }
        } else {
            String::from_utf8_lossy(first)
                .trim_end_matches('\0')
                .to_string()
        };
        sym_names.push(Some(name));
    }

    // ---- .text 重定位 ----
    let mut relocs: Vec<Reloc> = Vec::with_capacity(text.nreloc);
    for i in 0..text.nreloc {
        let at = text.reloc + i * RELOC_LEN;
        if b.len() < at + RELOC_LEN {
            return Err("目标文件被截断（重定位表不完整）".to_string());
        }
        let va = u32le(b, at)?;
        let sidx = u32le(b, at + 4)? as usize;
        let ty = u16le(b, at + 8)?;
        if ty != REL32 {
            return Err(format!("不支持的重定位类型 0x{ty:04X}（只支持 REL32）"));
        }
        let name = sym_names
            .get(sidx)
            .and_then(|x| x.clone())
            .ok_or_else(|| format!("重定位引用了不存在的符号下标 {sidx}"))?;
        let (kind, target) = if let Some(t) = sym_target(&name) {
            (RelocKind::Line, t)
        } else if name == PUTCHAR_SYMBOL {
            (RelocKind::Putchar, 0)
        } else if name == GETCHAR_SYMBOL {
            (RelocKind::Getchar, 0)
        } else {
            return Err(format!("不认识的重定位符号 `{name}`"));
        };
        relocs.push(Reloc {
            at: va,
            kind,
            target,
        });
    }

    Ok(Chunk {
        line,
        code,
        relocs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(line: u32, code: Vec<u8>, relocs: Vec<Reloc>) -> Chunk {
        Chunk { line, code, relocs }
    }

    #[test]
    fn header_is_standard_coff() {
        let b = encode(&ch(7, vec![0x90, 0x90], vec![]));
        assert_eq!(u16le(&b, 0).unwrap(), MACHINE_AMD64);
        assert_eq!(&b[0..2], &[0x64, 0x86], "小端 0x8664");
        assert_eq!(u16le(&b, 2).unwrap(), 2, "两个节：.text / .bfmeta");
        assert_eq!(u16le(&b, 16).unwrap(), 0, "SizeOfOptionalHeader 必须为 0");
        // 节名
        assert_eq!(&b[HEADER_LEN..HEADER_LEN + 5], b".text");
        assert_eq!(&b[HEADER_LEN + SEC_LEN..HEADER_LEN + SEC_LEN + 7], b".bfmeta");
    }

    #[test]
    fn roundtrip_with_relocs() {
        let c = ch(
            3,
            vec![0xE8, 0, 0, 0, 0, 0x0F, 0x84, 0, 0, 0, 0],
            vec![
                Reloc {
                    at: 1,
                    kind: RelocKind::Putchar,
                    target: 0,
                },
                Reloc {
                    at: 7,
                    kind: RelocKind::Line,
                    target: 12,
                },
            ],
        );
        let back = decode(&encode(&c)).unwrap();
        assert_eq!(back.line, 3);
        assert_eq!(back.code, c.code);
        assert_eq!(back.relocs, c.relocs);
    }

    #[test]
    fn reloc_entries_use_rel32() {
        let c = ch(
            0,
            vec![0x0F, 0x84, 0, 0, 0, 0],
            vec![Reloc {
                at: 2,
                kind: RelocKind::Line,
                target: 9,
            }],
        );
        let b = encode(&c);
        let text = &b[HEADER_LEN..HEADER_LEN + SEC_LEN];
        let reloc_raw = u32le(text, 24).unwrap() as usize;
        assert_eq!(u16le(text, 32).unwrap(), 1, "一条重定位");
        assert_eq!(u32le(&b, reloc_raw).unwrap(), 2, "VirtualAddress = 字段偏移");
        assert_eq!(u16le(&b, reloc_raw + 8).unwrap(), REL32);
        // 符号表里能查到 bf$0009
        assert!(b.windows(7).any(|w| w == b"bf$0009"), "符号名应在表里");
    }

    #[test]
    fn long_symbol_names_go_to_string_table() {
        let c = ch(
            0,
            vec![0xE8, 0, 0, 0, 0],
            vec![Reloc {
                at: 1,
                kind: RelocKind::Getchar,
                target: 0,
            }],
        );
        let b = encode(&c);
        let s = String::from_utf8_lossy(&b).to_string();
        assert!(s.contains(GETCHAR_SYMBOL), "长符号名应写进字符串表");
    }

    #[test]
    fn legacy_container_is_rejected() {
        let mut b = encode(&ch(0, vec![0x90], vec![]));
        b[0..4].copy_from_slice(b"BFO1");
        assert!(decode(&b).unwrap_err().contains("重新汇编"));
        let mut b2 = encode(&ch(0, vec![0x90], vec![]));
        b2[0..4].copy_from_slice(b"BFO2");
        assert!(decode(&b2).unwrap_err().contains("重新汇编"));
    }

    #[test]
    fn foreign_object_is_rejected() {
        let mut b = encode(&ch(0, vec![0x90], vec![]));
        b[0..2].copy_from_slice(&0x14cu16.to_le_bytes()); // i386
        assert!(decode(&b).unwrap_err().contains("Machine"));
    }

    #[test]
    fn symbol_targets_parse_both_directions() {
        assert_eq!(sym_target("bf$0012"), Some(12));
        assert_eq!(sym_target("__bf_putchar"), None);
        assert_eq!(line_symbol(12), "bf$0012");
    }
}
