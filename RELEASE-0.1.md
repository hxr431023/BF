# BF 0.1 — pre-release

**BF** is a lightweight Brainfuck toolchain written in Rust with zero third-party dependencies. Source goes through three separate stages — BF → IR → OBJ → BFX — and every stage is its own DLL, so the compiler can be embedded, scripted, or driven from the GUI.

Built from the 0.8.0 sources in this repository. Published as `0.1` because the pipeline shape is the part being announced, not the internal build number.

## Three-stage pipeline

| Stage | Component | Input → Output |
|---|---|---|
| Compile | `BF-IR.dll` (`bfc`) | BF source → text IR, one line per instruction, file suffix `.pic` |
| Assemble | `IRMC.dll` (`irmc`) | IR → **one `.o` object file per instruction**, written straight to disk as it goes |
| Pack & run | `MCRT.dll` (`mcrt`) | `.o` directory → `.bfx` image, then optionally runs it |

Because objects land on disk one by one, a syntax or jump error surfaces at the exact instruction that caused it, and the directory of objects *is* the target file set. Packing links them and, only when `Print` / `Read` are used, appends a fixed 28-byte console lib (`FF 25` thunks + two host function slots, filled with native `GetStdHandle` + `WriteFile`/`ReadFile`) to the end of the image — so the console capability travels with the program.

## Language features

- The 8 classic instructions `+ - > < . , [ ]`
- `{ }` as `if`, `( )` as "do N times", sharing one bracket stack with `[ ]` and reporting mismatched closes with a byte offset
- Numeric arguments on every instruction: `+5`, `-3`, `*3`, `/4`, `,2`
- Four read-and-combine forms: `,+,` `,-,` `,*,` `,/,` — read two characters and store `a+b`, `a-b`, `a*b`, `a/b` (floor; a zero divisor yields 0) into the current cell
- `>` and `<` emit **no instruction at all** — they only accumulate a static offset; all reads and writes are addressed by that offset
- `[` / `]` become a `Jz` / `Jnz` pair with absolute line-number targets; no labels, no relative jumps
- No IR-level optimisation by design: `+++--` stays five instructions so every IR line maps back to one source character

## GUI, CLI, DLL

- Double-click `dist\BFText.exe` → GUI with Compile / Assemble / Pack & Run / Clear IR / Help
- `dist\BFText.exe file.bf` → console mode, same pipeline without a window
- `BF-IR.dll`, `IRMC.dll`, `MCRT.dll` expose a C ABI, with matching `.def` / `.lib` / `.h` for MSVC implicit linking

![](https://raw.githubusercontent.com/hxr431023/BF/main/shot-3-packrun.png)

![](https://raw.githubusercontent.com/hxr431023/BF/main/shot-4-console.png)

## Localisation

Not a single UI string is hard-coded: all of them live in `lang\en.lerf` and `lang\zh.lerf` (86 keys each) and are read through `lerf.dll`. Default is English; set `BFIR_LANG=zh` for Chinese. Both files pass `lerf_validate`.

![](https://raw.githubusercontent.com/hxr431023/BF/main/shot-zh-5-help.png)

## Quick start

```powershell
pwsh -NoProfile -File build.ps1          # cargo build --release --workspace + dist\ + import libs
dist\BFText.exe                          # GUI
dist\BFText.exe tests\samples\19_hello.bf  # console mode
```

## Verified

- `cargo test --release` → 45 passed
- `tests\samples\19_hello.bf` → 785 IR lines → 785 `.o` objects → 5745-byte `.bfx` image → prints `Hello, BF!`

## Known limitations

- `[<]`-style loops whose body only moves the pointer never terminate: `>` `<` emit no instruction, so the body compiles to an empty jump pair
- The IR layer performs no optimisation whatsoever — by design
- BF-IR itself only compiles; execution belongs to the pack stage

Each `.o` is a **standard COFF object** (the MSVC `.obj` format): `dumpbin /headers`, `/symbols`, `/relocations` read it directly, relocations are `IMAGE_REL_AMD64_REL32` against symbols `bf$NNNN` / `__bf_putchar` / `__bf_getchar`, and the IR line number sits in a `.bfmeta` section.

Pre-release: interfaces, the `.pic` IR text format and the `.bfx` image layout may still change. Objects from the earlier custom container (magic `BFO1` / `BFO2`) are rejected with an explicit "re-assemble" message.

---

# BF 0.1 — 预发布

**BF** 是用 Rust 写的轻量 Brainfuck 工具链，零第三方依赖。源码走三段彼此独立的阶段 —— BF → IR → OBJ → BFX —— 每一段都是一个独立 DLL，所以这套编译器既能嵌进别的程序，也能被脚本调用，也能由图形界面驱动。

本版本由仓库里 0.8.0 的源码构建。对外发成 `0.1`，因为这次要公布的是流水线形态，不是内部构建号。

## 三段流水线

| 阶段 | 组件 | 输入 → 输出 |
|---|---|---|
| 编译 | `BF-IR.dll`（`bfc`） | BF 源码 → 文本 IR，一条指令一行，后缀 `.pic` |
| 汇编 | `IRMC.dll`（`irmc`） | IR → **每条指令一个 `.o` 目标文件**，边汇编边落盘 |
| 打包运行 | `MCRT.dll`（`mcrt`） | `.o` 目录 → `.bfx` 镜像，按需直接运行 |

因为目标文件是一个个写到磁盘上的，语法错或跳转错会停在真正出问题的那条指令上，而那一整个目录就是目标文件集合。打包时把它们链接起来，并且**只有**用到 `Print` / `Read` 时，才在镜像末尾追加固定 28 字节的控制台 lib（`FF 25` 跳板 + 两个槽，槽里是原生 `GetStdHandle` + `WriteFile`/`ReadFile` 实现的地址）—— 控制台能力跟着程序走。

## 语言特性

- 经典八条指令 `+ - > < . , [ ]`
- 每条指令都能带数字参数：`+5`、`-3`、`*3`、`/4`、`,2`
- 四种「读两次再合成」：`,+,` `,-,` `,*,` `,/,` —— 读两个字符，把 `a+b`、`a-b`、`a*b`、`a/b`（向下取整，除数为 0 得 0）写进当前格
- `>` `<` **不产生任何指令**，只累加静态偏移；所有读写都按这个偏移寻址
- `[` / `]` 编成一对 `Jz` / `Jnz`，跳转目标是绝对行号；不做标签、不做相对跳转
- IR 层故意不做任何优化：`+++--` 就是五条指令，保证每条 IR 能对回一个源码字符

## 图形、命令行、DLL

- 双击 `dist\BFText.exe` → 图形界面，按钮为 Compile / Assemble / Pack & Run / Clear IR / Help
- `dist\BFText.exe 文件.bf` → 控制台模式，同一条流水线，不开窗口
- `BF-IR.dll`、`IRMC.dll`、`MCRT.dll` 都是 C ABI，配套 `.def` / `.lib` / `.h`，可用 MSVC 隐式链接

![](https://raw.githubusercontent.com/hxr431023/BF/main/shot-zh-3-packrun.png)

## 多语言

界面文案没有一句写死在代码里，全部存在 `lang\en.lerf` 与 `lang\zh.lerf`（各 86 键），由 `lerf.dll` 解析。默认英文，`BFIR_LANG=zh` 切中文。两个文件都通过 `lerf_validate` 校验。

## 快速上手

```powershell
pwsh -NoProfile -File build.ps1            # cargo build --release --workspace 并产出 dist\ 与 import 库
dist\BFText.exe                            # 图形界面
dist\BFText.exe tests\samples\19_hello.bf  # 控制台模式
```

## 已验证

- `cargo test --release` → 45 项全部通过
- `tests\samples\19_hello.bf` → 785 条 IR → 785 个 `.o` → 5745 字节 `.bfx` 镜像 → 打印 `Hello, BF!`

## 已知限制

- `[<]` 这类循环体只移动指针的写法跑不完：`>` `<` 不产生指令，循环体编译出来是空的跳转对
- IR 层不做任何优化 —— 这是设计选择
- BF-IR 本身只负责编译，执行属于打包阶段

每个 `.o` 都是**标准 COFF 目标文件**（也就是 MSVC 的 `.obj` 格式）：`dumpbin /headers` `/symbols` `/relocations` 都能直接读，重定位是 `IMAGE_REL_AMD64_REL32`，符号为 `bf$NNNN` / `__bf_putchar` / `__bf_getchar`，IR 行号存在 `.bfmeta` 节里。

预发布说明：接口、`.pic` 文本 IR 格式、`.bfx` 镜像布局都可能变。早期自定义容器（magic `BFO1` / `BFO2`）的目标文件会被明确拒绝并提示重新汇编。
