# BF 0.2 — pre-release

BF 0.2 is the first version that builds and runs on **two platforms from one source tree**: the
same Rust code produces a Windows toolchain (`BFText.exe` + three DLLs) and a Linux one
(`BFText` + three `.so`), and on Linux the generated machine code talks to the terminal by issuing
raw `write(2)` / `read(2)` **system calls** — no libc `stdio`, no Rust `println!`.

## What's new since 0.1

### Language

- Four read-and-combine forms: `,+,` `,-,` `,*,` `,/,` — read two characters, store `a+b`, `a-b`,
  `a*b`, `a/b` (floor; a zero divisor yields 0, no `#DE`) into the current cell. `,+,` existed in
  0.1; the other three are new.
- IR gained `RegSub` / `RegMul` / `RegDiv`, so `_1 - _2`, `_1 * _2`, `_1 / _2` are first-class
  IR lines (still one IR line per source action, still no optimisation).

### Console library

- Windows: the two slots of the 28-byte console lib now hold **native Win32** implementations
  (`GetStdHandle` + `WriteFile` / `ReadFile`) instead of Rust's `stdout` / `stdin`.
- Linux: the same two slots hold **hand-written syscall stubs** — `mov rax,1 / mov rdi,1 / syscall`
  to write one byte, `xor eax,eax / xor edi,edi / syscall` to read one, on a `mmap`'d RWX page.
- The 28-byte layout (`FF 25` thunk ×2 + two `u64` slots) is identical on both platforms; only the
  addresses in the slots differ, so `.o` files and images stay byte-identical except for those 16
  bytes.

### Linux port

- `./build.sh` builds everything into `dist/linux/`: `BFText`, `libBF-IR.so`, `libIRMC.so`,
  `libMCRT.so`, plus Linux-flavoured `BF-IR.h` / `IRMC.h` / `MCRT.h` and `lang/*.lerf`.
- Only three things are platform-specific, all behind `cfg`:

  | | Windows | Linux |
  |---|---|---|
  | prologue takes the context from | `rcx` (Win64) | `rdi` (SysV) |
  | executable memory | `VirtualAlloc` + `FlushInstructionCache` | `mmap(PROT_READ\|WRITE\|EXEC, …)` |
  | console I/O | `GetStdHandle` + `WriteFile` / `ReadFile` | `syscall` `write` / `read` |

- No GUI on Linux (`--gui` prints a hint and points at the command line).
- `lerf.dll` is a Windows binary, so Linux does not need it at all: the new in-tree parser
  (`src/lerf.rs`) handles the language files, and `BFIR_LANG=zh ./dist/linux/BFText --help`
  still speaks Chinese; only when no language file exists does it fall back to built-in English.

### LERF parser, now spec-conformant

- New module `src/lerf.rs` (part of `bf_ir`) implements `parse_lerf_file` / `load_lerf_table` /
  `lerf_lookup` **byte for byte as the LERF parser spec describes them**, replacing the earlier
  minimal `<ID>text<ID/>` reader. Both platforms share the one implementation.
- `lang/en.lerf` and `lang/zh.lerf` were migrated to the native entry form `<id>body<id>` (and the
  three-line header `LERF.utf8` / `BF.V0.8.0` / `0`); all **86 keys** per file survived unchanged,
  verified key by key.
- Behaviours now matched on purpose, not by accident: ids keep their spaces, `rfind("<id>")`
  truncates a body from the **last** occurrence, duplicate ids let the later one win, `=value`
  (equals at byte 0) drops the line, `<id` without `>` drops the line, `#` only starts a comment
  at line start, bodies may be empty, zero entries means "parse failed", and the language
  whitelist is exactly `zh` — everything else (`zh-CN`, `ZH`, empty) is `en`.
- The file lookup also accepts the spec's standard layout `resources/cmd/<lang>.lerf` next to
  `lang/<lang>.lerf`, and the external `lerf.dll` / `liblerf.so` stays a first-choice reader when
  present; the in-tree parser is the fallback (and the only reader on Linux).
- Above the spec, one product-level layer is kept deliberately: a missing id falls back to the
  compiled-in English table instead of surfacing as a bare id. Both language files stay 86/86.

### Unchanged by design

- One IR line per source action, no IR-level or machine-code-level optimisation.
- One object file per IR instruction, standard COFF (`.text` + `.bfmeta` + `IMAGE_REL_AMD64_REL32`).
- `>` and `<` still emit nothing; reads and writes are addressed by the accumulated static offset.

## Verification

- `cargo test --release` — **67 passed** on two platforms, including the five tests that execute
  generated machine code (the fake console is bridged from SysV to the image's `rcx`-based calling
  convention with a `mov edi, ecx; jmp rax` stub).
- `cargo check --target x86_64-pc-windows-msvc` — passes, so the Windows branch is intact.
- CLI: `BFText tests/samples/19_hello.bf --run` prints `Hello, BF!`; `printf 'AB' | BFText ,+,. --run`
  gives `0x83`, `,-,` `FC` → `0x03`, `,*,` `!`+2 → `B`, `,/,` `X!` → `0x02`.
- Three `.so` chained through `ctypes`: `bfc_compile` (20 IR lines) → `irmc_emit` (20 `.o`) →
  `mcrt_pack` (237-byte image) → `mcrt_run_file` → prints `@`.

## Downloads

- `dist/` — Windows: `BFText.exe`, `BF-IR.dll`, `IRMC.dll`, `MCRT.dll`, `.lib` / `.def` / `.h`
- `dist/linux/` — Linux: `BFText`, `libBF-IR.so`, `libIRMC.so`, `libMCRT.so`, headers, language files

---

# BF 0.2 —— 预发布

BF 0.2 是第一个**同一份源码出两个平台**的版本：用同一份 Rust 代码同时产出 Windows 工具链
（`BFText.exe` + 三个 DLL）和 Linux 工具链（`BFText` + 三个 `.so`），而且在 Linux 上生成的机器码
是用**裸系统调用** `write(2)` / `read(2)` 跟终端打交道的 —— 不经 libc 的 `stdio`，也不走 Rust 的
`println!`。

## 相对 0.1 的变化

### 语言

- 四种「读两次再合成」：`,+,` `,-,` `,*,` `,/,` —— 读两个字符，把 `a+b`、`a-b`、`a*b`、
  `a/b`（向下取整，除数为 0 得 0，不触发 `#DE`）写进当前格。0.1 只有 `,+,`，另外三种是新的。
- IR 新增 `RegSub` / `RegMul` / `RegDiv`，`_1 - _2`、`_1 * _2`、`_1 / _2` 都是正式 IR 行
  （仍然一条源码动作对一行 IR，仍然不做任何优化）。

### 控制台运行库

- Windows：28 字节控制台 lib 的两个槽里换成**系统原生**实现（`GetStdHandle` + `WriteFile` /
  `ReadFile`），不再是 Rust 的 `stdout` / `stdin`。
- Linux：同样两个槽里是**现写的系统调用桩** —— 写一字节是 `mov rax,1 / mov rdi,1 / syscall`，
  读一字节是 `xor eax,eax / xor edi,edi / syscall`，桩放在 `mmap` 出来的 RWX 页里。
- 28 字节布局（`FF 25` 跳板 ×2 + 两个 `u64` 槽）两边一模一样，只有槽里的地址不同，所以除这 16 字节
  之外 `.o` 与镜像逐字节相同。

### Linux 移植

- `./build.sh` 把东西全部产出到 `dist/linux/`：`BFText`、`libBF-IR.so`、`libIRMC.so`、`libMCRT.so`，
  外加 Linux 版 `BF-IR.h` / `IRMC.h` / `MCRT.h` 与 `lang/*.lerf`。
- 全平台相关的东西只有三处，都用 `cfg` 分开：

  | | Windows | Linux |
  |---|---|---|
  | 前言从哪个寄存器取上下文 | `rcx`（Win64） | `rdi`（SysV） |
  | 可执行内存 | `VirtualAlloc` + `FlushInstructionCache` | `mmap(PROT_READ\|WRITE\|EXEC, …)` |
  | 控制台 I/O | `GetStdHandle` + `WriteFile` / `ReadFile` | `syscall` 的 `write` / `read` |

- Linux 没有图形界面（`--gui` 会提示改用命令行）。
- `lerf.dll` 是 Windows 二进制，所以 Linux 上 `src/lang.rs` 直接解析 `lang/*.lerf`
  （`<ID>正文<ID/>`），`BFIR_LANG=zh ./dist/linux/BFText --help` 照样出中文；连语言文件都没有才退回
  内置英文。

### LERF 解析器：改为严格对齐规范

- 新模块 `src/lerf.rs`（属于 `bf_ir`）实现 `parse_lerf_file` / `load_lerf_table` / `lerf_lookup`，
  **逐字对齐《LERF 语言文件解析器说明》**，替换掉早先那个只认 `<ID>正文<ID/>` 的极简读取器；
  两个平台共用同一份实现。
- `lang/en.lerf`、`lang/zh.lerf` 迁移成原生条目形态 `<id>正文<id>`，文件头改成规范的三行
  `LERF.utf8` / `BF.V0.8.0` / `0`；两份文件各 **86 键**，逐条比对确认文案零变化。
- 以下行为现在是**特意对齐**的，不再是碰巧：id 原样保留空格；`rfind("<id>")` 从**最后一次**出现处
  截断正文；重复 id 后者覆盖前者；`=value`（`=` 在第 0 字节）整行丢弃；`<id` 缺 `>` 整行丢弃；
  `#` 只有行首才算注释；正文可以为空串；零条目即解析失败；语言白名单只有 `zh`，其余
  （`zh-CN`、`ZH`、空串）一律按 `en`。
- 文件查找额外接受规范里的标准布局 `resources/cmd/<lang>.lerf`（`lang/<lang>.lerf` 仍然优先）；
  外部 `lerf.dll` / `liblerf.so` 存在时仍是首选读取器，自带解析器负责兜底（Linux 上只有它）。
- 在规范之上刻意保留一层产品级兜底：某条 id 缺失时回落到编译进程序的内置英文表，而不是把裸 id
  显示给用户。两份语言文件仍是 86/86 对齐。

### 刻意不变的

- 一条源码动作对一行 IR，IR 层和机器码层都不做优化。
- 一条 IR 一个目标文件，标准 COFF（`.text` + `.bfmeta` + `IMAGE_REL_AMD64_REL32`）。
- `>` `<` 仍然不产生指令，读写都按累加出来的静态偏移寻址。

## 验证

- `cargo test --release` —— 两平台 **67 项全过**（新增 14 项 LERF 规范测试），其中 5 项是真跑生成的机器码（测试自己的假控制台
  用 `mov edi, ecx; jmp rax` 从 SysV 桥到镜像的 `rcx` 调用约定）。
- `cargo check --target x86_64-pc-windows-msvc` —— 通过，Windows 分支没写坏。
- 命令行：`BFText tests/samples/19_hello.bf --run` 打印 `Hello, BF!`；`printf 'AB' | BFText ,+,. --run`
  得 `0x83`，`,-,` `FC` → `0x03`，`,*,` `!`+2 → `B`，`,/,` `X!` → `0x02`。
- 三个 `.so` 用 `ctypes` 串起来：`bfc_compile`（20 行 IR）→ `irmc_emit`（20 个 `.o`）→
  `mcrt_pack`（237 字节镜像）→ `mcrt_run_file` → 打印 `@`。

## 下载

- `dist/` —— Windows：`BFText.exe`、`BF-IR.dll`、`IRMC.dll`、`MCRT.dll`、`.lib` / `.def` / `.h`
- `dist/linux/` —— Linux：`BFText`、`libBF-IR.so`、`libIRMC.so`、`libMCRT.so`、头文件、语言文件
