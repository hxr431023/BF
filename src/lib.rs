//! bfc 核心库 —— 纯编译器：只把 BF 源码翻成文本 IR，不负责执行。
//!
//! BF 源码 --compile--> IR 指令表 --to_ir_text--> 文本 IR
//!                          ^--parse_ir--            （可读回，便于往返校验）
//!
//! 文本 IR 操作码：
//!   `+3(1)`            偏移 3 处加 1
//!   `-0(4)`            偏移 0 处减 4
//!   `Mul(0, 3)`        偏移 0 处乘 3
//!   `Div(0, 4)`        偏移 0 处除 4
//!   `Print(3)`         输出偏移 3 处
//!   `Read(3)`          读入到偏移 3 处
//!   `Read(_1)`         读入到特殊变量 `_1`（不是磁带格子）
//!   `_1 + _2`          特殊变量 `_2` 累加到 `_1`
//!   `Store(0, _1)`     把 `_1` 写进偏移 0 处的格子
//!   `Jz(0, 0008)`      偏移 0 处为 0 时跳到第 8 条
//!   `Jnz(0, 0003)`     偏移 0 处不为 0 时跳到第 3 条
//!
//! `>` `<` 不产生指令，只累加偏移。
//!
//! 三种括号：
//!   `[ ]` while   —— 先测后做
//!   `{ }` if      —— 只做一次
//!   `( )` count   —— 做 N 次（N = 进入时该格的值），结束把该格清零
//!
//! 数字后缀：`+N` `-N` `*N` `/N` `,N`，不写数字就是 1。
//! `,+,` 是 `,2` 的另一种写法：读两次输入、相加后写进当前格。
//! `*` `/` 必须紧跟数字才算指令，否则这个字符直接丢弃。没有注释语法：源码里除八条指令、两种括号和数字以外的东西全部当垃圾丢掉。
//!
//! IR 里的 `_1` `_2` 是**临时变量**，不属于 8 条指令建出来的那套地址空间（格子），
//! 只能用 `Store(OFF, _1)` 落回某个格子。

use std::fmt;

pub mod coff;
pub mod conlib;
pub mod ffi;
pub mod lerf;
pub mod mc;
pub mod obj;

pub const TAPE_SIZE: isize = 30_000;
pub const VERSION: &str = "0.8.0";

/// IR 指令
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add {
        off: isize,
        delta: u8,
    },
    Sub {
        off: isize,
        delta: u8,
    },
    /// 当前格乘 k（按 8 位取模）
    Mul {
        off: isize,
        k: u32,
    },
    /// 当前格除 k（k ≥ 1，向下取整）
    Div {
        off: isize,
        k: u32,
    },
    Print {
        off: isize,
    },
    Read {
        off: isize,
    },
    /// 读入到特殊变量 `_idx`
    ReadReg {
        idx: u32,
    },
    /// `_dst + _src`：把 `_src` 累加到 `_dst`
    RegAdd {
        dst: u32,
        src: u32,
    },
    /// `_dst - _src`
    RegSub {
        dst: u32,
        src: u32,
    },
    /// `_dst * _src`（按 8 位取模）
    RegMul {
        dst: u32,
        src: u32,
    },
    /// `_dst / _src`（向下取整；`_src` 为 0 时结果为 0）
    RegDiv {
        dst: u32,
        src: u32,
    },
    /// 把特殊变量 `_idx` 写进偏移 off 的格子
    StoreReg {
        off: isize,
        idx: u32,
    },
    /// 该处为 0 就跳走（`[` `{` `(` 都用它开头）
    Jz {
        off: isize,
        target: usize,
    },
    /// 该处不为 0 就跳回去
    Jnz {
        off: isize,
        target: usize,
    },
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Op::Add { off, delta } => write!(f, "+{off}({delta})"),
            Op::Sub { off, delta } => write!(f, "-{off}({delta})"),
            Op::Mul { off, k } => write!(f, "Mul({off}, {k})"),
            Op::Div { off, k } => write!(f, "Div({off}, {k})"),
            Op::Print { off } => write!(f, "Print({off})"),
            Op::Read { off } => write!(f, "Read({off})"),
            Op::ReadReg { idx } => write!(f, "Read(_{idx})"),
            Op::RegAdd { dst, src } => write!(f, "_{dst} + _{src}"),
            Op::RegSub { dst, src } => write!(f, "_{dst} - _{src}"),
            Op::RegMul { dst, src } => write!(f, "_{dst} * _{src}"),
            Op::RegDiv { dst, src } => write!(f, "_{dst} / _{src}"),
            Op::StoreReg { off, idx } => write!(f, "Store({off}, _{idx})"),
            Op::Jz { off, target } => write!(f, "Jz({off}, {target:04})"),
            Op::Jnz { off, target } => write!(f, "Jnz({off}, {target:04})"),
        }
    }
}

// ---------------------------------------------------------------- 词法小工具

/// 读一串十进制数字；一个都没有就返回 None（此时 `i` 不动）
fn read_num(src: &[u8], mut i: usize) -> (Option<u64>, usize) {
    let start = i;
    let mut v: u64 = 0;
    while i < src.len() && src[i].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((src[i] - b'0') as u64);
        i += 1;
    }
    if i == start {
        (None, i)
    } else {
        (Some(v), i)
    }
}

/// 括号种类
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    While,
    If,
    Count,
}

struct Frame {
    kind: Kind,
    /// 占位 Jz 在 ops 里的下标，等收尾时回填 target
    jz_idx: usize,
    /// 开括号那一刻的累计偏移（条件/计数器所在格）
    off: isize,
    /// 开括号的源码字节位置，仅用于报错
    pos: usize,
}

fn opener(c: u8) -> u8 {
    match c {
        b']' => b'[',
        b'}' => b'{',
        _ => b'(',
    }
}

fn closer(c: u8) -> u8 {
    match c {
        b'[' => b']',
        b'{' => b'}',
        _ => b')',
    }
}

fn set_target(op: &mut Op, target: usize) {
    if let Op::Jz { target: t, .. } = op {
        *t = target;
    }
}

/// `,N` / `,+,` 的展开：读 N 次到 `_1.._N`，逐个累加到 `_1`，再写回偏移 off 的格子
fn emit_read_sum(ops: &mut Vec<Op>, off: isize, k: u32) {
    for idx in 1..=k {
        ops.push(Op::ReadReg { idx });
    }
    for src_i in 2..=k {
        ops.push(Op::RegAdd {
            dst: 1,
            src: src_i,
        });
    }
    ops.push(Op::StoreReg { off, idx: 1 });
}

/// `,X,` 的展开（X 是 `+ - * /`）：读两个字符到 `_1` `_2`，
/// 在 `_1` 上算出 `_1 X _2`，再写回偏移 off 的格子
fn emit_read_combine(ops: &mut Vec<Op>, off: isize, op: u8) {
    ops.push(Op::ReadReg { idx: 1 });
    ops.push(Op::ReadReg { idx: 2 });
    ops.push(match op {
        b'-' => Op::RegSub { dst: 1, src: 2 },
        b'*' => Op::RegMul { dst: 1, src: 2 },
        b'/' => Op::RegDiv { dst: 1, src: 2 },
        _ => Op::RegAdd { dst: 1, src: 2 },
    });
    ops.push(Op::StoreReg { off, idx: 1 });
}

// ---------------------------------------------------------------- 编译

/// BF 源码 -> IR 指令表
pub fn compile(src: &[u8]) -> Result<Vec<Op>, String> {
    let mut ops: Vec<Op> = Vec::new();
    let mut cur: isize = 0; // 累计偏移
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0usize;

    while i < src.len() {
        match src[i] {
            // ---------------- 加 / 减：一个字符一条指令，不合并、不攒净值
            b'+' | b'-' => {
                let up = src[i] == b'+';
                let (n, ni) = read_num(src, i + 1);
                i = ni;
                let delta = (n.unwrap_or(1) & 0xFF) as u8;
                ops.push(if up {
                    Op::Add { off: cur, delta }
                } else {
                    Op::Sub { off: cur, delta }
                });
                continue;
            }

            // ---------------- 乘 / 除：必须紧跟数字，否则这个字符丢弃
            b'*' | b'/' => {
                let is_mul = src[i] == b'*';
                let (n, ni) = read_num(src, i + 1);
                let Some(k) = n else {
                    i += 1; // 没有数字：丢弃该字符，不动 cur 也不出指令
                    continue;
                };
                i = ni;
                let k = k.min(u32::MAX as u64) as u32;
                if is_mul {
                    ops.push(Op::Mul { off: cur, k });
                } else if k == 0 {
                    return Err("division by zero '/'".to_string());
                } else {
                    ops.push(Op::Div { off: cur, k });
                }
                continue;
            }

            // ---------------- > < 不生成指令，只累加偏移
            b'>' | b'<' => {
                let mut d: isize = 0;
                while i < src.len() && matches!(src[i], b'>' | b'<') {
                    d += if src[i] == b'>' { 1 } else { -1 };
                    i += 1;
                }
                cur += d;
                continue;
            }

            b'.' => ops.push(Op::Print { off: cur }),

            // ---------------- 逗号：`,` 读 1 个；`,N` 读 N 个相加；
            // `,+,` `,-,` `,*,` `,/,` 读两个，按中间那个运算符合成后写进当前格
            b',' => {
                if let (Some(&mid), Some(&next)) = (src.get(i + 1), src.get(i + 2)) {
                    if next == b',' && matches!(mid, b'+' | b'-' | b'*' | b'/') {
                        emit_read_combine(&mut ops, cur, mid);
                        i += 3; // 跳过 `,` X `,` 三个字节
                        continue;
                    }
                }
                let (n, ni) = read_num(src, i + 1);
                i = ni;
                let k = n.unwrap_or(1).max(1).min(u32::MAX as u64) as u32;
                if k == 1 {
                    ops.push(Op::Read { off: cur });
                } else {
                    emit_read_sum(&mut ops, cur, k);
                }
                continue;
            }

            // ---------------- 开括号：先占一条 Jz，目标待回填
            b'[' | b'{' | b'(' => {
                let kind = match src[i] {
                    b'[' => Kind::While,
                    b'{' => Kind::If,
                    _ => Kind::Count,
                };
                stack.push(Frame {
                    kind,
                    jz_idx: ops.len(),
                    off: cur,
                    pos: i,
                });
                ops.push(Op::Jz { off: cur, target: 0 });
            }

            // ---------------- 闭括号：按种类补尾巴，再回填开头的 Jz
            b']' | b'}' | b')' => {
                let close = src[i];
                let Some(f) = stack.pop() else {
                    return Err(format!(
                        "byte {i}: '{}' without a matching '{}'",
                        close as char,
                        opener(close) as char
                    ));
                };
                if src[f.pos] != opener(close) {
                    return Err(format!(
                        "byte {i}: '{}' closes a '{}' opened at byte {}",
                        close as char, src[f.pos] as char, f.pos
                    ));
                }

                match f.kind {
                    Kind::While => {
                        let jnz_idx = ops.len();
                        ops.push(Op::Jnz {
                            off: cur,
                            target: f.jz_idx + 1,
                        });
                        set_target(&mut ops[f.jz_idx], jnz_idx);
                    }
                    Kind::If => {
                        let after = ops.len();
                        set_target(&mut ops[f.jz_idx], after);
                    }
                    Kind::Count => {
                        ops.push(Op::Sub { off: f.off, delta: 1 });
                        let jnz_idx = ops.len();
                        ops.push(Op::Jnz {
                            off: f.off,
                            target: f.jz_idx + 1,
                        });
                        set_target(&mut ops[f.jz_idx], jnz_idx);
                    }
                }
            }

            // 其他字符一律丢弃（没有注释语法，非指令字符就是注释）
            _ => {}
        }
        i += 1;
    }

    if let Some(f) = stack.last() {
        return Err(format!(
            "byte {}: '{}' without a matching '{}'",
            f.pos,
            src[f.pos] as char,
            closer(src[f.pos]) as char
        ));
    }

    Ok(ops)
}

/// IR 指令表 -> 文本（带四位顺序号）
pub fn to_ir_text(ops: &[Op]) -> String {
    let mut s = String::new();
    for (i, op) in ops.iter().enumerate() {
        s.push_str(&format!("{i:04}  {op}\n"));
    }
    s
}

// ---------------------------------------------------------------- IR 解析

pub fn parse_ir(text: &str) -> Result<Vec<Op>, String> {
    let mut ops = Vec::new();

    for (lineno, raw) in text.lines().enumerate() {
        let mut line = raw.trim();
        // 没有注释语法：空行跳过，其余每一行都必须是一条合法指令
        if line.is_empty() {
            continue;
        }

        // 允许行首带顺序号，例如 "0003  +1(2)"
        if let Some(pos) = line.find(char::is_whitespace) {
            let head = &line[..pos];
            if !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()) {
                line = line[pos..].trim();
            }
        }

        ops.push(parse_op(line).map_err(|e| format!("line {}: {e}", lineno + 1))?);
    }

    Ok(ops)
}

/// `_12` -> 12
fn parse_reg(t: &str) -> Result<u32, String> {
    t.trim()
        .strip_prefix('_')
        .ok_or_else(|| format!("'{}' is not a _register", t.trim()))?
        .parse()
        .map_err(|_| "register index is not a number".to_string())
}

pub fn parse_op(line: &str) -> Result<Op, String> {
    // 裸加裸减: +3(1) / -0(4)
    if line.starts_with('+') || line.starts_with('-') {
        let is_add = line.starts_with('+');
        let rest = &line[1..];
        let open = rest.find('(').ok_or("missing '('")?;
        let close = rest.rfind(')').ok_or("missing ')'")?;
        let off: isize = rest[..open]
            .trim()
            .parse()
            .map_err(|_| "offset is not an integer")?;
        let delta: u8 = rest[open + 1..close]
            .trim()
            .parse()
            .map_err(|_| "delta is not an integer in 0-255")?;
        return Ok(if is_add {
            Op::Add { off, delta }
        } else {
            Op::Sub { off, delta }
        });
    }

    // 特殊变量四则: _1 + _2 / _1 - _2 / _1 * _2 / _1 / _2
    if line.starts_with('_') {
        for (ch, ctor) in [
            ('+', 0u8),
            ('-', 1),
            ('*', 2),
            ('/', 3),
        ] {
            if let Some((dst, rest)) = line.split_once(ch) {
                let dst = parse_reg(dst)?;
                let src = parse_reg(rest)?;
                return Ok(match ctor {
                    0 => Op::RegAdd { dst, src },
                    1 => Op::RegSub { dst, src },
                    2 => Op::RegMul { dst, src },
                    _ => Op::RegDiv { dst, src },
                });
            }
        }
        return Err("needs '_dst OP _src' with OP in + - * /".to_string());
    }

    let open = line.find('(').ok_or("missing '('")?;
    let close = line.rfind(')').ok_or("missing ')'")?;
    let name = line[..open].trim();
    let inside = &line[open + 1..close];

    match name {
        // 单参数指令：Print(3) / Read(3) / Read(_1)
        "Print" | "Read" => {
            let arg = inside.trim();
            if arg.starts_with('_') {
                if name == "Read" {
                    return Ok(Op::ReadReg {
                        idx: parse_reg(arg)?,
                    });
                }
                return Err("Print(_x) does not exist; use Store(OFF, _x)".to_string());
            }
            let off: isize = arg.parse().map_err(|_| "offset is not an integer")?;
            Ok(if name == "Print" {
                Op::Print { off }
            } else {
                Op::Read { off }
            })
        }
        // Mul(0, 3) / Div(0, 4)
        "Mul" | "Div" => {
            let (off_txt, k_txt) = inside.split_once(',').ok_or("needs (OFF, K)")?;
            let off: isize = off_txt
                .trim()
                .parse()
                .map_err(|_| "offset is not an integer")?;
            let k: u32 = k_txt.trim().parse().map_err(|_| "k is not an integer")?;
            if name == "Div" && k == 0 {
                return Err("division by zero".to_string());
            }
            Ok(if name == "Mul" {
                Op::Mul { off, k }
            } else {
                Op::Div { off, k }
            })
        }
        // Store(0, _1)
        "Store" => {
            let (off_txt, reg_txt) = inside.split_once(',').ok_or("needs (OFF, _N)")?;
            let off: isize = off_txt
                .trim()
                .parse()
                .map_err(|_| "offset is not an integer")?;
            Ok(Op::StoreReg {
                off,
                idx: parse_reg(reg_txt)?,
            })
        }
        // 双参数指令：Jz(0, 0008) / Jnz(0, 0003)
        "Jz" | "Jnz" => {
            let mut parts = inside.split(',');
            let off_txt = parts.next().unwrap_or("");
            let dst_txt = parts.next().ok_or("needs (OFF, TARGET)")?;
            if parts.next().is_some() {
                return Err("needs exactly (OFF, TARGET)".to_string());
            }
            let off: isize = off_txt
                .trim()
                .parse()
                .map_err(|_| "offset is not an integer")?;
            let target: usize = dst_txt
                .trim()
                .parse()
                .map_err(|_| "target is not an instruction number")?;
            Ok(if name == "Jz" {
                Op::Jz { off, target }
            } else {
                Op::Jnz { off, target }
            })
        }
        "Base" => Err("Base not implemented yet".to_string()),
        _ => Err(format!("unknown instruction '{name}'")),
    }
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    fn ir(src: &str) -> String {
        to_ir_text(&compile(src.as_bytes()).unwrap())
            .trim_end()
            .to_string()
    }

    #[test]
    fn basic_add() {
        // 一个 + 一条指令，不合并
        assert_eq!(
            ir("++++"),
            "0000  +0(1)\n0001  +0(1)\n0002  +0(1)\n0003  +0(1)"
        );
        assert_eq!(ir("+4"), "0000  +0(4)");
        assert_eq!(ir("+"), "0000  +0(1)");
    }

    #[test]
    fn add_with_counts() {
        assert_eq!(ir("+5++"), "0000  +0(5)\n0001  +0(1)\n0002  +0(1)");
        assert_eq!(ir("+300"), "0000  +0(44)"); // 8 位截断
        assert_eq!(ir("-3"), "0000  -0(3)");
        assert_eq!(ir("+10-3"), "0000  +0(10)\n0001  -0(3)");
        assert_eq!(ir("+0"), "0000  +0(0)"); // +0 也照出，不吞
    }

    #[test]
    fn mul_div() {
        assert_eq!(ir("*3"), "0000  Mul(0, 3)");
        assert_eq!(ir("+2*3"), "0000  +0(2)\n0001  Mul(0, 3)");
        assert_eq!(ir(">+8/4"), "0000  +1(8)\n0001  Div(1, 4)");
        // 没有数字就丢弃该字符
        assert_eq!(ir("* / comment"), "");
        assert_eq!(ir("// hello"), "");
        assert_eq!(ir("a * b"), "");
    }

    #[test]
    fn div_by_zero() {
        let e = compile(b"/0").unwrap_err();
        assert!(e.contains("division by zero"), "{e}");
    }

    #[test]
    fn read_single() {
        assert_eq!(ir(","), "0000  Read(0)");
        assert_eq!(ir(",1"), "0000  Read(0)");
    }

    #[test]
    fn read_many_sums_inputs() {
        assert_eq!(
            ir(",3"),
            "0000  Read(_1)\n\
             0001  Read(_2)\n\
             0002  Read(_3)\n\
             0003  _1 + _2\n\
             0004  _1 + _3\n\
             0005  Store(0, _1)"
        );
    }

    #[test]
    fn read_many_respects_offset() {
        assert_eq!(
            ir(">,2"),
            "0000  Read(_1)\n\
             0001  Read(_2)\n\
             0002  _1 + _2\n\
             0003  Store(1, _1)"
        );
    }

    #[test]
    fn read_two_by_operator_form() {
        // `,X,`：读两个字符，按中间那个运算符合成，再写进当前格
        assert_eq!(ir(",+,"), ir(",2"));
        assert_eq!(
            ir(",+,"),
            "0000  Read(_1)\n0001  Read(_2)\n0002  _1 + _2\n0003  Store(0, _1)"
        );
        assert_eq!(
            ir(",-,"),
            "0000  Read(_1)\n0001  Read(_2)\n0002  _1 - _2\n0003  Store(0, _1)"
        );
        assert_eq!(
            ir(",*,"),
            "0000  Read(_1)\n0001  Read(_2)\n0002  _1 * _2\n0003  Store(0, _1)"
        );
        assert_eq!(
            ir(",/,"),
            "0000  Read(_1)\n0001  Read(_2)\n0002  _1 / _2\n0003  Store(0, _1)"
        );
        // 偏移照样跟着走
        assert_eq!(
            ir(">,-,<"),
            "0000  Read(_1)\n0001  Read(_2)\n0002  _1 - _2\n0003  Store(1, _1)"
        );
        // 中间不是四则运算符就不是 `,X,`：两个逗号各读一次
        assert_eq!(ir(",x,"), "0000  Read(0)\n0001  Read(0)");
    }

    #[test]
    fn move_no_fold() {
        assert_eq!(ir(">+++"), "0000  +1(1)\n0001  +1(1)\n0002  +1(1)");
    }

    #[test]
    fn net_cancel() {
        // 旧版本会抵消成 +0(1)，现在一条不省
        assert_eq!(
            ir("+++--"),
            "0000  +0(1)\n0001  +0(1)\n0002  +0(1)\n0003  -0(1)\n0004  -0(1)"
        );
    }

    #[test]
    fn offsets() {
        assert_eq!(
            ir(">+>++>+++."),
            "0000  +1(1)\n\
             0001  +2(1)\n\
             0002  +2(1)\n\
             0003  +3(1)\n\
             0004  +3(1)\n\
             0005  +3(1)\n\
             0006  Print(3)"
        );
    }

    #[test]
    fn sub_op() {
        assert_eq!(
            ir("+++>----<"),
            "0000  +0(1)\n\
             0001  +0(1)\n\
             0002  +0(1)\n\
             0003  -1(1)\n\
             0004  -1(1)\n\
             0005  -1(1)\n\
             0006  -1(1)"
        );
    }

    #[test]
    fn negative_off() {
        assert_eq!(
            ir("+++<++"),
            "0000  +0(1)\n\
             0001  +0(1)\n\
             0002  +0(1)\n\
             0003  +-1(1)\n\
             0004  +-1(1)"
        );
    }

    #[test]
    fn non_instruction_chars_ignored() {
        // 没有注释语法：除指令与数字外的字符一律丢弃
        assert_eq!(
            ir("这是注释 +++++"),
            "0000  +0(1)\n0001  +0(1)\n0002  +0(1)\n0003  +0(1)\n0004  +0(1)"
        );
        assert_eq!(ir("# not a directive\n+"), "0000  +0(1)");
        assert_eq!(ir("// same here\n."), "0000  Print(0)");
    }

    #[test]
    fn empty_source() {
        assert_eq!(ir(""), "");
    }

    // ---- [ ] while ----

    #[test]
    fn loop_basic() {
        assert_eq!(
            ir("+[-.]"),
            "0000  +0(1)\n0001  Jz(0, 0004)\n0002  -0(1)\n0003  Print(0)\n0004  Jnz(0, 0002)"
        );
    }

    #[test]
    fn loop_copy() {
        assert_eq!(
            ir("+[>+<-]"),
            "0000  +0(1)\n0001  Jz(0, 0004)\n0002  +1(1)\n0003  -0(1)\n0004  Jnz(0, 0002)"
        );
    }

    #[test]
    fn loop_nested() {
        assert_eq!(
            ir("+[[-]]"),
            "0000  +0(1)\n\
             0001  Jz(0, 0005)\n\
             0002  Jz(0, 0004)\n\
             0003  -0(1)\n\
             0004  Jnz(0, 0003)\n\
             0005  Jnz(0, 0002)"
        );
    }

    #[test]
    fn loop_net_move_uses_cell_at_close() {
        assert_eq!(
            ir("+[>+]"),
            "0000  +0(1)\n0001  Jz(0, 0003)\n0002  +1(1)\n0003  Jnz(1, 0002)"
        );
    }

    // ---- { } if ----

    #[test]
    fn if_block() {
        assert_eq!(ir("+{+}"), "0000  +0(1)\n0001  Jz(0, 0003)\n0002  +0(1)");
    }

    #[test]
    fn if_block_mid_program() {
        assert_eq!(
            ir("+{+}>."),
            "0000  +0(1)\n0001  Jz(0, 0003)\n0002  +0(1)\n0003  Print(1)"
        );
    }

    // ---- ( ) count ----

    #[test]
    fn count_loop() {
        assert_eq!(
            ir("+(.)"),
            "0000  +0(1)\n0001  Jz(0, 0004)\n0002  Print(0)\n0003  -0(1)\n0004  Jnz(0, 0002)"
        );
    }

    #[test]
    fn count_loop_counts_own_cell() {
        assert_eq!(
            ir("+(>+<)"),
            "0000  +0(1)\n0001  Jz(0, 0004)\n0002  +1(1)\n0003  -0(1)\n0004  Jnz(0, 0002)"
        );
    }

    #[test]
    fn mixed_brackets() {
        assert_eq!(
            ir("+[{+}](.)"),
            "0000  +0(1)\n\
             0001  Jz(0, 0004)\n\
             0002  Jz(0, 0004)\n\
             0003  +0(1)\n\
             0004  Jnz(0, 0002)\n\
             0005  Jz(0, 0008)\n\
             0006  Print(0)\n\
             0007  -0(1)\n\
             0008  Jnz(0, 0006)"
        );
    }

    #[test]
    fn bracket_errors() {
        assert!(compile(b"]").is_err());
        assert!(compile(b"+[").is_err());
        assert!(compile(b"+[>+").is_err());
        assert!(compile(b"+{").is_err());
        assert!(compile(b"+(").is_err());
        assert!(compile(b"+[}").is_err());
        assert!(compile(b"+{)").is_err());
    }

    #[test]
    fn bracket_error_names_the_pair() {
        let e = compile(b"+[}").unwrap_err();
        assert!(e.contains("closes a '['"), "{e}");
        let e = compile(b"+[>+").unwrap_err();
        assert!(e.contains("without a matching ']'"), "{e}");
    }

    #[test]
    fn round_trip() {
        for src in [
            ">+>++>+++.<,",
            "+[-.]",
            "+[[-]]+",
            "+[>+<-]>.",
            "+{+}>.",
            "+(.)",
            "+[{+}](.)",
            "+5*3>+8/4,3",
            ",5",
            ",+,",
            ",-,",
            ",*,",
            ",/,",
            ",+,*3",
        ] {
            let ops = compile(src.as_bytes()).unwrap();
            let text = to_ir_text(&ops);
            let back = parse_ir(&text).unwrap();
            assert_eq!(ops, back, "src = {src}");
            assert_eq!(to_ir_text(&back), text, "src = {src}");
        }
    }

    #[test]
    fn ir_parses_without_index() {
        assert_eq!(parse_ir("+1(2)\nPrint(1)").unwrap().len(), 2);
        assert_eq!(parse_ir("\n\n+0(1)\n").unwrap().len(), 1);
        // 没有注释语法：非指令行直接报错，不会被悄悄跳过
        assert!(parse_ir("# 注释\n+0(1)").is_err());
        assert!(parse_ir("// 注释\n+0(1)").is_err());
        assert!(parse_ir("Add(0)").is_err());
        assert!(parse_ir("Jz(0)").is_err());
        assert!(parse_ir("Jz(0, 1, 2)").is_err());
        assert!(parse_ir("Div(0, 0)").is_err());
        assert_eq!(
            parse_ir("Jz(0, 0005)").unwrap(),
            vec![Op::Jz { off: 0, target: 5 }]
        );
        assert_eq!(
            parse_ir("Jnz(-2, 3)").unwrap(),
            vec![Op::Jnz { off: -2, target: 3 }]
        );
        assert_eq!(
            parse_ir("Mul(0, 3)\nDiv(0, 4)").unwrap(),
            vec![Op::Mul { off: 0, k: 3 }, Op::Div { off: 0, k: 4 }]
        );
        assert_eq!(
            parse_ir("Read(_1)\n_1 + _2\nStore(0, _1)").unwrap(),
            vec![
                Op::ReadReg { idx: 1 },
                Op::RegAdd { dst: 1, src: 2 },
                Op::StoreReg { off: 0, idx: 1 },
            ]
        );
    }
}
