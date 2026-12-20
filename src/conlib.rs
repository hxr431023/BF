//! 控制台运行库 —— 只有程序里真的出现 `.`（Print）或 `,`（Read）时，
//! 打包器才把这一段追加进 `.bfx` 镜像。
//!
//! 目标文件里不再为每条打印/读取指令各存一份地址，而是统一 `call` 到这里的
//! 两个跳板；跳板在打包时才定下来，槽里放的是承载进程提供的真正 I/O 函数。
//!
//! ```text
//!   偏移  0  __bf_putchar : jmp qword ptr [rip+12]      6 字节
//!   偏移  6  __bf_getchar : jmp qword ptr [rip+14]      6 字节
//!   偏移 12  slot_putchar : u64 宿主 putchar 的地址     8 字节
//!   偏移 20  slot_getchar : u64 宿主 getchar 的地址     8 字节
//! ```
//!
//! 两个跳板都是尾跳（`jmp`，不是 `call`），所以调用方的返回地址还在栈上，
//! 宿主函数 `ret` 之后直接回到镜像里的下一条指令，不多一次压栈。
//! 位置无关：`jmp [rip+disp32]` 的位移在打包时按镜像里的实际地址算好。

/// putchar 跳板的偏移
pub const THUNK_PUTCHAR: usize = 0;
/// getchar 跳板的偏移
pub const THUNK_GETCHAR: usize = 6;
/// putchar 地址槽的偏移
pub const SLOT_PUTCHAR: usize = 12;
/// getchar 地址槽的偏移
pub const SLOT_GETCHAR: usize = 20;
/// 整段长度（固定）
pub const LIB_BYTES: usize = 28;

fn thunk(v: &mut [u8], at: usize, base: usize, slot: usize) {
    // FF 25 disp32 : jmp qword ptr [rip+disp32]
    v[at] = 0xFF;
    v[at + 1] = 0x25;
    let disp = (base + slot) as isize - (base + at + 6) as isize;
    v[at + 2..at + 6].copy_from_slice(&(disp as i32).to_le_bytes());
}

/// 按镜像里的实际位置生成这一段：`base` 是这段代码在镜像里的起始偏移，
/// `putchar` / `getchar` 是承载进程提供的两个函数地址。
pub fn build(base: usize, putchar: usize, getchar: usize) -> Vec<u8> {
    let mut v = vec![0u8; LIB_BYTES];
    thunk(&mut v, THUNK_PUTCHAR, base, SLOT_PUTCHAR);
    thunk(&mut v, THUNK_GETCHAR, base, SLOT_GETCHAR);
    v[SLOT_PUTCHAR..SLOT_PUTCHAR + 8].copy_from_slice(&(putchar as u64).to_le_bytes());
    v[SLOT_GETCHAR..SLOT_GETCHAR + 8].copy_from_slice(&(getchar as u64).to_le_bytes());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_fixed() {
        let v = build(0x1000, 0xAABB, 0xCCDD);
        assert_eq!(v.len(), LIB_BYTES);
        assert_eq!(&v[0..2], &[0xFF, 0x25]);
        assert_eq!(&v[6..8], &[0xFF, 0x25]);
        // putchar 跳板：目标槽在 base+12，跳板自身结尾在 base+6
        let d = i32::from_le_bytes([v[2], v[3], v[4], v[5]]);
        assert_eq!(d, 6);
        let d2 = i32::from_le_bytes([v[8], v[9], v[10], v[11]]);
        assert_eq!(d2, 14 - 6);
        assert_eq!(
            u64::from_le_bytes(v[12..20].try_into().unwrap()),
            0xAABB,
            "槽里应当是宿主的 putchar 地址"
        );
        assert_eq!(
            u64::from_le_bytes(v[20..28].try_into().unwrap()),
            0xCCDD,
            "槽里应当是宿主的 getchar 地址"
        );
    }
}
