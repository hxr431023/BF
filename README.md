# BF-IR — Brainfuck → IR 编译器（中间代码用文本 IR 表示）

用 Rust 写的轻量 BF 工具链，零第三方依赖，**Windows 与 Linux 同一份源码**。

| 发布 | 标签 | 内容 |
|---|---|---|
| 最新：`BF 0.2 (pre-release)` | `v0.2` → `b83b138` | 加上 `,-,` `,*,` `,/,`、控制台改系统原生、**首个 Linux 版**（`dist/linux/`） |
| 首个：`BF 0.1 (pre-release)` | `v0.1` → `9785274`（仓库第一个提交） | 三段流水线 BF → IR → OBJ → BFX 的初版 |

下载与说明：<https://github.com/hxr431023/BF/releases>

一个仓库产出两套（Windows / Linux），每套四件：

| 产物 | Windows | Linux |
|---|---|---|
| 主程序 | `dist\BFText.exe`（双击开图形界面，带参数走控制台） | `dist/linux/BFText`（只有命令行） |
| IR 转换器 | `dist\BF-IR.dll` | `dist/linux/libBF-IR.so` |
| 汇编 + 打包 | `dist\IRMC.dll`、`dist\MCRT.dll` | `dist/linux/libIRMC.so`、`libMCRT.so` |
| 链接件 | `BF-IR.lib` `.def` `BF-IR.h` 等 | 三个 `.h`，直接 `-lBF-IR` |

三个动态库都是 C ABI，C/C++/C#/Python 都能调。

当前实现八条 BF 指令 `+ - > < . , [ ]`，外加 `{ }`（if）、`( )`（做 N 次）两种括号，以及 `+n -n *n /n`、`,N` 和 `,+,` `,-,` `,*,` `,/,` 这些带参数/带运算的写法。

界面与命令行文案**不写死在代码里**，全部存在 `lang/*.lerf` 语言文件：优先走外部 `lerf.dll` / `liblerf.so`，
没有库时用自带的规范解析器（`src/lerf.rs`，按《LERF 语言文件解析器说明》逐条实现），两边都默认英文、`BFIR_LANG=zh` 切中文。
详见[语言文件](#语言文件-lerf)。

## 核心设计

`>` `<` **不产生任何指令**，只累加成静态偏移；IR 里没有「移动指针」这种操作，所有读写直接按累计偏移寻址。

`[` `]` 编译成一对 `Jz` / `Jnz`，跳转目标是**绝对行号**（IR 行首那四位数字），不做标签、不做相对偏移。

```
BF 源码 --compile--> 文本 IR
```

## 括号怎么变成跳转

整个编译器只有一遍扫描，`[` `{` `(` 三者开头的处理**完全一样**：先占一条目标为 0 的 `Jz`，把它的下标压栈；到底该补什么尾巴，等闭括号到了才知道。

| 符号 | 语义 | 开括号 | 闭括号时补什么 | `Jz` 指哪 |
|---|---|---|---|---|
| `[ ]` | while：不为 0 就一直做 | 占位 `Jz(off)` | `Jnz(off, 开+1)`，条件取 `]` 处的当前格 | 补出来的那条 `Jnz` |
| `{ }` | if：不为 0 就做一次 | 占位 `Jz(off)` | 不补 | 块后第一条（可能正好是程序末尾） |
| `( )` | count：做 N 次 | 占位 `Jz(off)` | `-off(1)` 再 `Jnz(off, 开+1)` | 补出来的那条 `Jnz` |

### while：`[ ]`

```
BF:  +++[>+++<-]>.
IR:
     0000  +0(1)
     0001  +0(1)
     0002  +0(1)
     0003  Jz(0, 0008)      ← `[`：当前格为 0 就跳到 0008（配对的 Jnz）
     0004  +1(1)
     0005  +1(1)
     0006  +1(1)
     0007  -0(1)
     0008  Jnz(0, 0004)     ← `]`：当前格不为 0 就跳回 0004（`[` 的下一条）
     0009  Print(1)
```

- `Jz` 跳到配对的 `Jnz` 那一条，不是跳到循环体之后 —— 所有跳转目标都落在真实指令上，不会出现悬空目标。被跳过时 `Jnz` 立刻再测一次同一格（此时必为 0），多一次判断换 IR 干净。
- `Jnz` 的条件取 `]` 处的当前格，不是 `[` 那一格。净位移为 0 时两者相同；不为 0 时这样才和真正的 BF 一致。
- `[]` 空循环 = `Jz` 指向紧跟的 `Jnz`、`Jnz` 指回自己：格子为 0 直接出去，不为 0 原地死循环。

### if：`{ }`

```
BF:  +{+}>.
IR:
     0000  +0(1)
     0001  Jz(0, 0003)      ← 为 0 就跳到 0003
     0002  +0(1)            ← 块体只跑一次
     0003  Print(1)
```

没有回跳，所以 `}` 时刻的 `ops.len()` 就是目标。块在程序末尾时，目标会等于**指令总数**，约定「目标 = 总条数」表示直接落到程序末尾（解释器里就是 `pc >= len` 停机）。

### count：`( )`

```
BF:  +(.)
IR:
     0000  +0(1)
     0001  Jz(0, 0004)
     0002  Print(0)         ← 块体
     0003  -0(1)            ← 编译器自己补的：计数格减 1
     0004  Jnz(0, 0002)     ← 还有剩就再来一遍，减到 0 就落下来
```

- 计数格固定是**开括号那一刻**的格子，所以 `+(>+<)` 也在减 `off 0`，与块内指针实际指向无关。
- 结束时该格必然是 0 —— 等价于 `[-]` 再跑 N 次，但作者不用自己写计数器。
- 块体净位移不为 0 也不会跑偏：减的是锁定好的那一格。

### 嵌套与配对

三种括号共用一个栈，闭括号必须和栈顶的开括号同种，否则报错（带字节位置）：

```
byte 1: '[' without a matching ']'
byte 0: ']' without a matching '['
byte 2: '}' closes a '[' opened at byte 1
```

## 数字参数与输入运算

每条指令后面都能跟一个十进制数，不写就是 1。

| 源码 | 含义 | IR |
|---|---|---|
| `+5` | 当前格加 5（`+++++` 同义） | `+0(5)` |
| `-3` | 当前格减 3 | `-0(3)` |
| `*3` | 当前格乘 3，按 8 位截断 | `Mul(0, 3)` |
| `/4` | 当前格除 4，向下取整 | `Div(0, 4)` |
| `,2` | 读 2 个字符，和写进当前格 | 见下 |
| `,+,` | 同 `,2`，"输入加输入" | 见下 |
| `,-,` | 读两次，`第一 - 第二` 写进当前格 | 见下 |
| `,*,` | 读两次，`第一 * 第二` 写进当前格 | 见下 |
| `,/,` | 读两次，`第一 / 第二` 写进当前格（向下取整，除数为 0 结果为 0） | 见下 |

几个约定：

- **一个 `+` 或 `-` 字符就是一条指令，绝不合并**：`+++` = 三条 `+0(1)`，`+++--` 也是五条（不会抵消成 `+0(1)`），`+0` 照样出 `+0(0)`。IR 要能逐条对回源码，所以宁可长。
- `*` `/` **必须紧跟数字才算指令**，否则那个字符直接丢掉（不会报错）。
- `/0` 是编译错误（`division by zero '/'`），`*0` 合法（结果恒为 0）。
- 加减量按 8 位取模：`+300` = `+0(44)`；乘除的 k 不取模，由执行端按 8 位截断。

### `,X,`：输入与输入四则运算

`X` 可以是 `+ - * /`：读两个字符分别进 `_1` `_2`，算出 `_1 X _2`，再写进当前格。

```
BF:  ,+,.
IR:
     0000  Read(_1)
     0001  Read(_2)
     0002  _1 + _2
     0003  Store(0, _1)
     0004  Print(0)
```

- `_1` `_2` 是**临时变量**，和 `>` `<` 建出来的那套地址空间（格子）不是一回事，不受偏移影响。
- `_1 + _2` 把右边累加进左边；要把结果落回格子，必须有一条 `Store(偏移, _1)`——这一步是编译器补的，源码里不用写。
- `,N` 是同一个机制的推广：读 N 次分别进 `_1…_N`，逐个累加到 `_1`，最后 `Store`。
- 注意 `,+,` 在纯 BF 里原本是"读、加 1、读"，在这套语法里含义变了；不想改语义就写 `,` `+` 分开（`+` 后不加数字仍是 +1，但会紧跟一个 `,`…所以真要那个含义请写 `,` `+1` `,`）。

四种运算符的 IR 只差中间那一条（其余三行完全一样）：

```
BF:  ,-,.         BF:  ,*,.         BF:  ,/,.
     0000  Read(_1)     0000  Read(_1)     0000  Read(_1)
     0001  Read(_2)     0001  Read(_2)     0001  Read(_2)
     0002  _1 - _2      0002  _1 * _2      0002  _1 / _2
     0003  Store(0, _1) 0003  Store(0, _1) 0003  Store(0, _1)
     0004  Print(0)     0004  Print(0)     0004  Print(0)
```

- `_1 - _2`：`sub [r14+dst], al`（al 先装 `_2`）
- `_1 * _2`：两个临时变量都 `movzx` 到 32 位，`imul eax, ecx`，再把 `al` 存回
- `_1 / _2`：`xor edx, edx` → `test ecx, ecx` → 除数为 0 走 `xor eax, eax`（结果 0，不触发 `#DE`）→ 否则 `div ecx`
- 中间那个字符不是 `+ - * /` 时就不是这个语法：两个逗号各读一次（`,x,` = `Read(0)` `Read(0)`）

## 文本 IR 格式（文件后缀 `.pic`）

`.pic` 是 **Precompiled Intermediate Code**（预编译中间代码）的缩写；文件名如 `IR\20261220-131014.pic`，内容就是下面这张表的纯文本。

| 文本 | 含义 |
|---|---|
| `+3(1)` | 累计偏移 3 处，本次加 1 |
| `-0(4)` | 累计偏移 0 处，本次减 4 |
| `Mul(0, 3)` | 累计偏移 0 处的格子乘 3（8 位截断） |
| `Div(0, 4)` | 累计偏移 0 处的格子除 4（向下取整，k ≥ 1） |
| `Print(3)` | 输出累计偏移 3 处的字节 |
| `Read(3)` | 读入一个字节到累计偏移 3 处 |
| `Read(_1)` | 读入一个字节到**临时变量** `_1`（不是格子） |
| `_1 + _2` | 把 `_2` 累加到 `_1` |
| `Store(0, _1)` | 把 `_1` 写进累计偏移 0 处的格子 |
| `Jz(0, 0008)` | 累计偏移 0 处为 0 时，跳到第 8 条指令 |
| `Jnz(0, 0003)` | 累计偏移 0 处不为 0 时，跳到第 3 条指令 |

- 加减用裸符号 `+` `-`，括号内是本次加减量（正整数）
- 其他指令用英文名 + 括号；`Jz` / `Jnz` 是两个参数：`(累计偏移, 目标行号)`
- 累计偏移 = 从程序开头累加 `>` 为 +1、`<` 为 -1，可为负（写作 `+-1(2)`）
- 行首四位数字是顺序号，解析时可带可不带
- **没有注释语法**：空行跳过，其余每一行都必须是一条合法指令，写错就报 `line N: ...`

## 三段流水线（BF → IR → OBJ → BFX，0.8.0）

从 0.8.0 起，"编译"和"解释"彻底分开，中间产物全部落在磁盘上，三段各自由一个 DLL 负责：

```text
  prog.bf  --BF-IR.dll-->  IR 文本 IR\<时间戳>.pic
           --IRMC.dll-->   OBJ\<时间戳>\0000.o 0001.o …（一条 IR 一个目标文件）
           --MCRT.dll-->   MC\<时间戳>.bfx（打包/链接好的可执行镜像）→ 映射执行
```

- **为什么一条 IR 一个目标文件**：每条指令编完就写盘，那个 `.o` 才是一个真正"可以单独拿出来看的"目标文件；
  出错时第几条、错在哪一段，文件名就是行号
- **汇编只管一条**（`IRMC.dll`）：`Chunk` 里只有这条指令的机器码和它自己的重定位表；跳转的 rel32 先写 0，
  目标行号记进表里，不回填、不链接、不执行
- **打包才回填**（`MCRT.dll`）：读回整个目录 → 按行号排好 → 算出每条指令在镜像里的偏移 →
  回填所有 rel32 → 补前言与尾声 → 写出 `.bfx`
- **执行**：`VirtualAlloc(PAGE_EXECUTE_READWRITE)` → 拷贝 → `FlushInstructionCache` → 当函数指针调用 → `VirtualFree`

### 目标文件 `.o`（标准 COFF，Windows x64）

不是自定义容器，**就是 MSVC 的 `.obj` 那套标准 COFF**：`dumpbin /headers`、`dumpbin /symbols`、
`dumpbin /relocations` 都能直接读，`link.exe` 也认（`File Type: COFF OBJECT`）。

```text
IMAGE_FILE_HEADER   20 字节   Machine 0x8664 (x64)，NumberOfSections 2，SizeOfOptionalHeader 0
节 1  .text          40 字节头  CNT_CODE | MEM_EXECUTE | MEM_READ | ALIGN_16
节 2  .bfmeta        40 字节头  CNT_INITIALIZED_DATA | MEM_READ | ALIGN_16，内容是 4 字节行号
.text 原始数据
.bfmeta 原始数据（u32 line）
.text 重定位表       每条 10 字节 { VirtualAddress u32; SymbolTableIndex u32; Type u16 }
                     Type 一律 IMAGE_REL_AMD64_REL32 (0x0004)
符号表               每条 18 字节、无 aux、StorageClass = EXTERNAL（2）
字符串表             以 u32 长度开头，超过 8 字节的符号名放这里
```

符号约定：

| 符号名 | 定义在哪 | 含义 |
|---|---|---|
| `bf$NNNN` | 每个 `.o` 把自己定义成 `bf$NNNN`（`.text+0`） | 第 NNNN 条 IR 的机器码起点；重定位按名字引用别人的 `bf$NNNN` |
| `__bf_putchar` | 未定义外部符号 | 控制台 lib 的打印跳板 |
| `__bf_getchar` | 未定义外部符号 | 控制台 lib 的读入跳板 |

`dumpbin /relocations` 看到的正是这种引用，例如 `0003.o` 的 `Jz`：

```text
 Offset    Type              Applied To         Index     Name
 00000009  REL32                      00000000         1  bf$0008
```

- 跳转目标等于「指令总数」时对应 `bf$NNNN`（NNNN = 总条数），打包器按「落到指令体末尾」处理，它不需要真的有定义
- 0.8.0 早期用的自定义容器（magic `BFO1` / `BFO2`）会被明确拒绝：`这是旧版自定义容器（BFO1/BFO2）的目标文件，请重新汇编（Assemble）`
- 机器码之外的信息（行号）放在 `.bfmeta` 节里，所以 `.o` 依然自描述：文件名是行号，节里再写一遍行号

### 控制台 lib（随镜像打包的那一段）

程序里只要出现 `.` 或 `,`，打包器就在镜像**末尾**追加 28 字节运行库（`src\conlib.rs`）：

```text
偏移  0  __bf_putchar : FF 25 disp32   jmp qword ptr [rip+12]
偏移  6  __bf_getchar : FF 25 disp32   jmp qword ptr [rip+14]
偏移 12  slot_putchar : u64  承载进程 putchar 的地址
偏移 20  slot_getchar : u64  承载进程 getchar 的地址
```

- 两个槽里填的是**系统原生**的控制台实现：`GetStdHandle` + `WriteFile` / `ReadFile`，不经 CRT 的 `FILE*` 缓冲，也不走 Rust 的 `println` 通路（句柄不可用时才退回 Rust 的 stdout/stderr）
- 目标文件里的打印/读取只写一条 `call rel32`，指向这两个跳板，重定位类型是 `Putchar` / `Getchar`；
  地址不散落在每条指令里，也不依赖 `Ctx` 现填
- 跳板是**尾跳**（`jmp` 不是 `call`），调用方的返回地址还在栈上，宿主函数 `ret` 之后直接回到镜像的下一条指令
- 槽里的地址在打包那一刻由承载进程给出（`mc::host_hooks()`）；没有 `.` `,` 的程序不带这段 lib，镜像就是纯指令体
- lib 放在尾声**之后**：循环跳出时会落到 `body_end`，那里必须是尾声的第一条指令，不能被 lib 挤开

### 长度变化（同一段程序）

`19_hello.bf`（785 条 IR）：0.7.0 的裸机器码 5685 字节 → 0.8.0 的镜像 5745 字节
（每条 `Print` 从 `call r12` 的 3 字节变成 `call rel32` 的 5 字节，多了 20 字节；末尾再加 28 字节控制台 lib）。


## 三种使用形态

### 1. 双击 = 图形模式

不弹控制台窗口，直接开界面：

```
[Compile] [Assemble] [Pack & Run] [Clear IR] [Help]
+---------------------------------------+
| 源码编辑区（预填 72 个 + 和 .，编译出 73 条） |
+---------------------------------------+
| IR 输出（只读）                        |
+---------------------------------------+
状态栏：Compile OK — N IR instructions · saved IR\xxxx.pic
      Assemble OK — N object file(s) · saved OBJ\xxxx
      Run OK — N byte(s) of image · saved MC\xxxx.bfx
```

- **Compile**：把编辑区内容编译成文本 IR，显示在下方，同时写进 `IR\` 子目录（exe 同级）
- **Assemble**：编译 → 存 IR → 逐条写成 `OBJ\<时间戳>\0000.o…`（一条 IR 一个文件），不执行
- **Pack & Run**：编译 → 存 IR → 写目标文件 → 打包成 `MC\<时间戳>.bfx` → 在控制台窗口里执行
- **Clear IR**：清空 `IR\`、`OBJ\`、`MC\` 三个目录（先弹确认框，正文列出三个完整路径；目录本身保留）。
  `OBJ\` 下面是一次汇编一个子目录，删完的目录也一起收掉。三处都空时只提示，不弹框
- **Help**：帮助窗，列出十条指令（八条 BF + `{ }` `( )`）的含义、按钮用途、命令行参数和 IR 格式

`IR\` / `OBJ\` / `MC\` 里每次操作都是一个新条目，按本地时间命名（`20261220-184940.pic`、`20261220-184940\`、`20261220-184941.bfx`），
同一秒内多次操作自动加 `_2`、`_3` 后缀，不会互相覆盖。编译失败不写文件。

### 2. 命令行 = 控制台模式

只要带参数，就走控制台，不会开窗口：

```bash
BFText.exe prog.bf                    # 编译，IR 打到屏幕
BFText.exe prog.bf -o prog.pic        # 编译，IR 写入指定文件
BFText.exe prog.bf --check            # 只检查语法，不打印 IR
BFText.exe prog.bf --run              # 编译后生成镜像并执行（输出到 stdout）
BFText.exe prog.bf --mc prog.mc       # 编译并把镜像字节写到指定文件
BFText.exe prog.bf --run --mc a.mc    # 两个一起：既存字节又执行
BFText.exe --gui                      # 从命令行强制开图形界面
BFText.exe --version / --help
```

退出码：`0` 成功，`1` 编译 / 读写 / 执行失败，`2` 参数错误。

> **为什么 cmd 里能看到输出了**：`BFText.exe` 编的是 GUI 子系统（双击不弹黑框），
> 而 GUI 子系统的进程被 cmd 启动时不会自动挂到父控制台，`println!` 写的句柄实际无效，
> 输出会被丢掉——表现就是 cmd 里跑它一个字都不显示（PowerShell 因为是管道捕获才看得到）。
> 现在 `main.rs` 在走命令行分支时会 `AttachConsole(ATTACH_PARENT_PROCESS)` 并把
> stdout/stderr 重新指向 `CONOUT$`；如果输出已经被重定向到文件或管道（`>`、`|`），
> 则保持原样不动，避免把输出从管道里抢走。

### 3. DLL = 嵌入式调用

三个 DLL，各管一段，文本一律 UTF-8，错误串用完记得释放：

| DLL | 干什么 | 导出 |
|---|---|---|
| `BF-IR.dll` | BF 源码 → 文本 IR | `bfc_version` / `bfc_compile` / `bfc_free` |
| `IRMC.dll` | IR 文本 → 一条一个 `.o` | `irmc_version` / `irmc_emit` / `irmc_obj_count` / `irmc_free` |
| `MCRT.dll` | `.o` 目录 → `.bfx` 镜像（并且能跑） | `mcrt_version` / `mcrt_pack` / `mcrt_run_file` / `mcrt_run_dir` / `mcrt_free` |

```c
/* ---- BF-IR.dll：BF 源码 -> 文本 IR ---- */
const char* bfc_version(void);                 /* "bfc 0.8.0 (BF-IR)" */
int32_t bfc_compile(const uint8_t* src, size_t src_len,
                    char** out_ir, char** out_err);   /* 0 成功 / 1 失败 */
void bfc_free(char* p);

/* ---- IRMC.dll：IR -> 目标文件（只汇编，不链接不执行）---- */
const char* irmc_version(void);                /* "irmc 0.8.0 (IR -> OBJ, one .o per instruction)" */
int32_t irmc_emit(const char* ir, const char* out_dir,
                  char** out_err);             /* 返回写了几个 .o，失败 -1 */
int32_t irmc_obj_count(const char* dir);        /* 目录里有几个 .o，失败 -1 */
void irmc_free(char* p);

/* ---- MCRT.dll：目标文件 -> 镜像 + 运行 ---- */
const char* mcrt_version(void);                /* "mcrt 0.8.0 (OBJ -> BFX, pack + run)" */
int32_t mcrt_pack(const char* obj_dir, const char* out_file,
                  char** out_err);             /* 返回镜像字节数，失败 -1 */
int32_t mcrt_run_file(const char* image_file, char** out_err);  /* 返回程序返回值，失败 -1 */
int32_t mcrt_run_dir(const char* obj_dir, char** out_err);      /* 打包并直接跑 */
void mcrt_free(char* p);
```

**C#（三段连着用）**

```csharp
[DllImport("BF-IR.dll", CharSet = CharSet.Ansi)]
static extern int bfc_compile(byte[] src, UIntPtr len, out IntPtr ir, out IntPtr err);

[DllImport("IRMC.dll", CharSet = CharSet.Ansi)]
static extern int irmc_emit(string ir, string dir, ref IntPtr err);

[DllImport("MCRT.dll", CharSet = CharSet.Ansi)]
static extern int mcrt_pack(string dir, string outFile, ref IntPtr err);

var bytes = Encoding.UTF8.GetBytes(">+>++>+++.");
bfc_compile(bytes, (UIntPtr)bytes.Length, out var ir, out var err);
var text = Marshal.PtrToStringUTF8(ir);          // 只有 6 行 IR
var e1 = IntPtr.Zero;
int n = irmc_emit(text, @"C:\tmp\obj", ref e1);   // n 个 .o
var e2 = IntPtr.Zero;
int size = mcrt_pack(@"C:\tmp\obj", @"C:\tmp\a.bfx", ref e2);
```

> 读返回值要用 UTF-8 解码（`PtrToStringUTF8`），不要用 `PtrToStringAnsi`，否则非 ASCII 字符会乱码。
> `.lib` / `.def` / `.h` 三个 DLL 都有，`dist\` 里分别是 `BF-IR.*`、`IRMC.*`、`MCRT.*`。

**C#**

```csharp
[DllImport("BF-IR.dll", CallingConvention = CallingConvention.Cdecl)]
static extern int bfc_compile(byte[] src, UIntPtr len, out IntPtr ir, out IntPtr err);

[DllImport("BF-IR.dll")]
static extern void bfc_free(IntPtr p);

var bytes = Encoding.UTF8.GetBytes(">+>++>+++.");
var rc = bfc_compile(bytes, (UIntPtr)bytes.Length, out var ir, out var err);
if (rc == 0) Console.WriteLine(Marshal.PtrToStringUTF8(ir));
else Console.WriteLine(Marshal.PtrToStringUTF8(err));
bfc_free(ir);
```

**Python**

```python
import ctypes
dll = ctypes.CDLL(r"C:\wpjc\my bf\dist\BF-IR.dll")
dll.bfc_compile.argtypes = [ctypes.c_char_p, ctypes.c_size_t,
                            ctypes.POINTER(ctypes.c_char_p), ctypes.POINTER(ctypes.c_char_p)]
dll.bfc_free.argtypes = [ctypes.c_char_p]
ir, err = ctypes.c_char_p(), ctypes.c_char_p()
rc = dll.bfc_compile(b">+>++>+++.", 9, ctypes.byref(ir), ctypes.byref(err))
if rc == 0:
    print(ir.value.decode("utf-8"))
dll.bfc_free(ir)
```

**C（隐式链接）**

```c
#include "BF-IR.h"
char* ir = NULL; char* err = NULL;
if (bfc_compile((const uint8_t*)src, strlen(src), &ir, &err) == 0) {
    puts(ir);
    bfc_free(ir);
}
```

## 语言文件（LERF）

所有用户可见文字——窗口标题、五个按钮、状态栏、确认框、Help 全文、`--help` / `--check` / 全部错误提示——
都不在代码里，而是存在语言文件中。读取有两条通路，按优先级：

1. **外部动态库**：Windows `lerf.dll`、Linux `liblerf.so`（有就用，随包分发）；
2. **程序自带的规范解析器** `src/lerf.rs`（`bf_ir::lerf`）——按《LERF 语言文件解析器说明》逐条实现，
   `parse_lerf_file` / `load_lerf_table` / `lerf_lookup` 的语义全部对齐，Windows 与 Linux 共用同一份代码。

```
dist\
├── BFText.exe
├── lerf.dll            # 可选：外部 LERF 解析器（缺了就用自带解析器）
└── lang\
    ├── en.lerf         # 英文（默认）
    └── zh.lerf         # 中文
```

### 切换语言

```bash
BFText.exe                          # 默认 en
set BFIR_LANG=zh && BFText.exe      # cmd
$env:BFIR_LANG='zh'; .\BFText.exe   # PowerShell
BFIR_LANG=zh ./dist/linux/BFText --help   # Linux
```

语言白名单**只有 `zh`**：`BFIR_LANG=zh` 是中文，其余一切值（`zh-CN`、`ZH`、空串）都当 `en`——
这是说明文档 6.8 的真实行为，要 `zh-CN` 生效请在调用方自己归一。
生效范围包括图形界面与控制台，Help 末尾会显示当前语言。

### 查找与回退顺序

1. `<exe>/lang/<code>.lerf`
2. `<exe>/resources/cmd/<code>.lerf`（说明文档 §3 的标准布局，两种放法都认）
3. 以上都失败 → 同一批路径下的 `en.lerf`
4. 还失败 → 程序内置的英文文案表（`lang.rs::builtin`），**任何情况下界面都不会空字**

动态库的查找顺序：`exe 同级` → `exe/tools/` → `%HDLL%/tools/`（Linux 找 `liblerf.so`、`lerf.so`）。
找不到库不影响语言功能——自带解析器顶上。

### 文件格式（严格按《LERF 语言文件解析器说明》）

```
LERF.utf8            ← 1 魔数行（不校验）
BF.V0.8.0            ← 2 版本串  <产品名>.V<主>.<次>.<修订>（不校验）
0                    ← 3 占位行（不校验）
# ---- 按钮 ----      ← # 在行首 = 注释
<1>Compile<1>        ← 条目·原生形态：<id>正文<id>（尾部再写一遍 <id> 当终止符）
msg.ok=成功           ← 条目·兼容形态：key=value
```

条目行的解析算法（逐字对应实现）：

- `line[0] == '<'`：`id` = 第一个 `<` 与第一个 `>` 之间的原文，**空格原样保留**
  （`< msg.ok>成功< msg.ok>` 的 id 是 `" msg.ok"`，查 `msg.ok` 查不到）；
  `正文` = `>` 之后到行尾；正文里 `rfind("<id>")` 命中就**从最后一次出现处截断**；
- 否则：`=` 必须不在行首（`=value` 整行丢弃），`key` / `value` 原样取出（键名两侧空格也算键名一部分）；
- 空行跳过；`#` 只在行首算注释，行中 `#` 属于正文；CRLF 去掉行尾 `\r`；
- 正文可以是空串；**不支持转义、多行值、引号**，正文就是一整行剩余部分；
- 重复 id → 后出现的覆盖先出现的（不是报错，也不保留第一条）；
- `<id`（缺 `>`）整行丢弃；头三行完全不校验（写成 `LERF.utf16` 也照跑）；
- **零条目 = 解析失败**（`None`）——返回成功只代表「至少一条」，不代表文件头合规；
- 不校验 id 字符集、不校验重复、不限正文字长。

`{0}` `{1}` 是占位符，由程序填值（`lang::fmt`）。值里能直接写 `>` `<`（不要写成 `&gt;`），
但不要写自己的尾部标记 `<同id>`，否则从那之后的内容会被截掉。

### 与「库直接返回 id」的差别

规范里 `lerf_lookup` 未命中是**原样返回 id 本身**，且**不做逐条回落**（zh 表缺某条不会去 en 里找）。
本程序在这之上多留了一层：库/文件里没有这条 id → 用 `builtin()` 的内置英文 → 最后才退化成 id，
所以界面上不会冒出 `88` 这种裸数字。中英两份文件仍要求 ID 一一对齐。

### ID 分段

| 段 | 用途 |
|---|---|
| `1`–`3`、`201`–`202` | 五个按钮里的主按钮与两段流水线按钮 |
| `4`–`13` | 状态栏、编译结果、Clear IR 确认框 |
| `50` | 窗口标题 |
| `60`–`91` | Help 对话框（`61`–`69`、`81`、`83`–`88` 是各指令与数字参数含义，`70`–`80` 是按钮、命令行与 IR 格式，`82` 是 Jz/Jnz 说明，`80` 显示当前语言） |
| `92`–`99` | 命令行运行 / 机器码输出 / 控制台标题 |
| `100`–`111` | `--help` 全文 |
| `112`–`123` | 命令行错误与成功提示 |
| `203`–`208` | Assemble / Pack & Run 的状态栏与说明 |

中英两份文件都是 **86 个键**，ID 一一对应；加文案时两边一起加，否则缺的那边回退内置英文。

### 校验语言文件

```bash
cargo test lerf                      # 14 项规范测试：空格 id、rfind 截断、重复覆盖、=value 丢弃、CRLF、BOM…
BFIR_LANG=zh ./dist/linux/BFText --help   # 中文，走自带解析器
```

```powershell
# Windows 上也可以直接问 lerf.dll：key_count / validate
Add-Type -TypeDefinition 'using System;using System.Runtime.InteropServices;
public class L{[DllImport("C:\\wpjc\\my bf\\dist\\lerf.dll")]
public static extern int lerf_key_count(string p);
[DllImport("C:\\wpjc\\my bf\\dist\\lerf.dll")]
public static extern int lerf_validate(string p);}'
[L]::lerf_key_count('C:\wpjc\my bf\lang\en.lerf')   # 期望 86
[L]::lerf_validate('C:\wpjc\my bf\lang\en.lerf')    # 期望 1
```

> `lerf_get` 返回的是**字节数**（含结尾 `\0`），未命中返回 `-1` 且不改写缓冲区；
> 从 DLL 取中文不能用 `PtrToStringAnsi`，必须按 UTF-8 解码。

## 构建

```bash
powershell -ExecutionPolicy Bypass -File build.ps1
```

脚本做七件事：`cargo build --release --workspace` → 复制 `bftext.exe` / `bf_ir.dll` / `irmc.dll` / `mcrt.dll` 到 `dist\`
（后两个改名成 `IRMC.dll` / `MCRT.dll`）→ 生成三个 `.def` 与 `IRMC.h` / `MCRT.h` → 调 MSVC `lib.exe` 生成三个 `.lib`
→ 复制 `lang\*.lerf` 到 `dist\lang\` → 把 `lerf.dll` 带进 `dist\` → 建好空的 `IR\` / `OBJ\` / `MC\`。
产物全部落在 `dist\`。

> 只用 `cargo build --release` 不会产出 `IRMC.dll` / `MCRT.dll`，它们是 workspace 成员 crate，必须带 `--workspace`。
> 脚本保存为 UTF-8 with BOM，否则 Windows PowerShell 5.1 按 ANSI 解析会把中文注释当乱码。

### Linux（云电脑 / 服务器上编译）

```bash
./build.sh          # 需要 cargo 在 PATH 里，零第三方依赖
```

产物落在 `dist/linux/`：

| 文件 | 作用 |
|---|---|
| `BFText` | 命令行前端（Linux 版**没有图形界面**，`--gui` 会提示改用命令行） |
| `libBF-IR.so` | BF → IR（`bfc_version` / `bfc_compile` / `bfc_free`） |
| `libIRMC.so` | IR → OBJ（一条 IR 一个 `.o`） |
| `libMCRT.so` | OBJ → BFX（打包 + 运行） |
| `BF-IR.h` / `IRMC.h` / `MCRT.h` | C 接口头（Linux 版，没有 `__declspec`） |
| `lang/*.lerf`、`IR/` `OBJ/` `MC/` | 文案与运行时目录 |

两个平台的差别只有三处，全部按 `cfg` 分开：

| 差别 | Windows | Linux |
|---|---|---|
| 前言怎么取上下文参数 | `mov rbx, [rcx]`（Win64：第一个参数在 RCX） | `mov rbx, [rdi]`（SysV：第一个参数在 RDI） |
| 可执行内存 | `VirtualAlloc` + `FlushInstructionCache` | `mmap(PROT_READ\|WRITE\|EXEC, MAP_PRIVATE\|ANONYMOUS)` |
| 控制台 I/O | `GetStdHandle` + `WriteFile` / `ReadFile` | **裸系统调用** `write(1, &ch, 1)` / `read(0, &ch, 1)`，不经 libc stdio |

控制台 lib 的 28 字节布局两边**完全一样**（`FF 25` 跳板 ×2 + 两个 u64 槽），只是槽里填的是各平台
自己的宿主桩地址：Windows 填 `native_putchar` / `native_getchar`，Linux 填两个现写的系统调用桩
（`syscall` 指令，`rax=1` 写出、`rax=0` 读入）。指令体两边逐字节相同，`.o` 还是同一套标准 COFF ——
二进制层面一致，差的只是"谁来提供那两个 I/O 地址"。

`lerf.dll` 是 Windows 二进制，Linux 上没有它也不影响：`src/lerf.rs` 是**自己实现**的规范解析器，两个平台共用同一份代码，
所以 `BFIR_LANG=zh ./dist/linux/BFText --help` 照样出中文；连语言文件都没有才退回内置英文。

## 发布与版本

GitHub 上只有两个标签，各对应一份预发布（`prerelease`）：

| 标签 | 提交 | 说明 |
|---|---|---|
| `v0.1` | `9785274` | 指向仓库**第一个**提交：HXR 0.8.0 那版三段流水线，只有 `,+,`，控制台走 Rust 的 stdout/stdin |
| `v0.2` | `c748e22` | 指向最新产物提交：四种 `,X,`、控制台改系统原生（Win32 / Linux 系统调用各一套）、`build.sh` 与 `dist/linux/`、LERF 解析器改为严格对齐规范（`src/lerf.rs`）|

发布说明正文放在仓库里的 `RELEASE-0.1.md` / `RELEASE-0.2.md`（英中双语，英文在前、中文在后并列），
两份文件同时也是 GitHub 上对应发布的正文来源。`.bfx` 镜像里那两个 I/O 槽存的是**打包进程**的桩地址，
跨进程重跑要重新打包——这一点两个平台一样。

## 已通过验证

`cargo test --release`：**67 项全过**（BF→IR 的语法、数字参数、乘除、`,N` 与 `,+, ,-, ,*, ,/,` 四种输入运算、负偏移、非指令字符忽略、空源、while/if/计数三种括号、嵌套、配对报错、IR 往返与解析；`.o` 的 COFF 头/节名/REL32 重定位校验、往返编解码、长符号名进字符串表、旧容器（BFO1/BFO2）拒绝、非 x64 machine 拒绝、缺行报错、`打包结果 == 一步到位汇编`、**控制台 lib 只在用到 `.`/`,` 时出现**；外加 3 项汇编结构检查 + 5 项**真跑机器码**）。

真机验证：

| 项 | 结果 |
|---|---|
| 双击启动 | 窗口 `BF-IR — Brainfuck → IR Compiler` 正常，860×700 |
| Compile | `19_hello.bf` → 785 条 IR，同时落盘 `IR\20261220-184939.pic` |
| Assemble | → `Assemble OK — 785 object file(s) · saved OBJ\20261220-184940`，目录里 `0000.o`…`0784.o` 一条一个 |
| Pack & Run | → `Run OK — 5745 byte(s) of image · saved MC\20261220-184941.bfx`，控制台打印 `Hello, BF!`（`shot-3-packrun.png` / `shot-4-console.png`） |
| 镜像里带控制台 lib | 镜像尾部 28 字节：`FF 25` 跳板 ×2 + 两个 u64 槽（实测槽里是 `0x7FFC…` 的真实函数地址） |
| 不带打印的程序 | `+++>++<-` 的镜像 = 前言 + 指令体 + 尾声，不多这 28 字节 |
| 三段 DLL 串起来 | `bfc_compile`（785 行 IR）→ `irmc_emit`（785 个 `.o`）→ `mcrt_pack`（5745 B）→ `mcrt_run_file` → 打印 `Hello, BF!` |
| `.o` 行号断档 | 删掉 `0002.o` → `目标文件行号不连续：第 2 个的 line 是 3（可能删过文件）` |
| Clear IR | 确认框 `Delete 8216 file(s) from the IR, OBJ and MC folders?` + 三个完整路径；点“是”后状态栏 `Deleted 8216 file(s) from the IR, OBJ and MC folders`，三个目录清空、`OBJ\` 子目录一并收掉（`shot-6-clear.png`） |
| Clear IR（空目录） | 不弹框，状态栏 `IR, OBJ and MC folders are already empty — nothing to clear` |
| 同秒多次操作 | 自动加 `_2` 后缀，不覆盖 |
| 英文界面 | 按钮 `Compile` / `Assemble` / `Pack & Run` / `Clear IR` / `Help`（`shot-3-packrun.png`） |
| 中文界面 | `BFIR_LANG=zh` → 按钮 `编译` / `汇编` / `打包运行` / `清空 IR` / `帮助`，状态栏 `运行成功 —— 5745 字节镜像 · 已存入 MC\20261220-185021.bfx`（`shot-zh-3-packrun.png`） |
| Help 双语 | 含八条 BF 指令 + `{ }` `( )` + 数字参数 + 三段流水线 + Assemble/Pack & Run 说明（`shot-5-help.png` / `shot-zh-5-help.png`） |
| 机器码执行（CLI） | `19_hello.bf --run` → stdout `Hello, BF!`，退出码 0 |
| 机器码执行（输入） | `18_input_add.bf --run` 喂 `A` → 输出 `@`（65 + `getchar` 读到的 -1 = 64） |
| LERF 语言文件 | `en.lerf` / `zh.lerf` 各 **86** 键，原生 `<id>正文<id>` 形态，自带解析器逐条对齐规范 |
| `BF-IR.dll` + P/Invoke | `bfc_version` 返回 `bfc 0.8.0 (BF-IR)` |
| 三个 `.lib` | MSVC 14.51 lib.exe 生成：`BF-IR.lib` 2034 B、`IRMC.lib` 2214 B、`MCRT.lib` 2392 B |

Linux（云电脑 Debian 6.6 / rustc 1.100.1，`./build.sh`）：

| 项 | 结果 |
|---|---|
| 构建 | `dist/linux/` 出 `BFText` 333 KB、`libBF-IR.so` 321 KB、`libIRMC.so` 359 KB、`libMCRT.so` 375 KB |
| `cargo test --release` | **67 项全过**，含 5 项真跑机器码 + 14 项 LERF 规范测试（宿主桩在 Linux 上经 `mov edi, ecx; jmp rax` 桥到 SysV） |
| Windows 分支没写坏 | `cargo check --target x86_64-pc-windows-msvc` 通过 |
| CLI 跑程序 | `BFText tests/samples/19_hello.bf --run` → `Hello, BF!` |
| 输入运算（真终端） | `printf 'AB' \| BFText ,+,. --run` → `0x83`；`,-,` `FC`→`0x03`；`,*,` `!`+2→`B`；`,/,` `X!`→`0x02` |
| 三段 `.so` 串联 | ctypes：`bfc_compile`（20 行 IR）→ `irmc_emit`（20 个 `.o`）→ `mcrt_pack`（237 B）→ `mcrt_run_file` → 打印 `@` |
| 中文文案 | `BFIR_LANG=zh BFText --help` → 中文（走自带规范解析器，没有 `lerf.dll` 也认）；`BFIR_LANG=zh-CN` → 英文（白名单只认 `zh`） |
| 控制台 I/O 落在 fd 上 | 同一段程序在管道和 `> file` 下都正确（`printf 'AB' \| … > out.bin` 得到 `0x83`），镜像尾 28 字节槽里是 RWX 页里的 `syscall` 桩地址，不经过进程内缓冲 |

## 目录

```
my bf/
├── Cargo.toml          # workspace 根：lib(bf_ir) + bin(bftext)，members = irmc / mcrt
├── build.ps1           # Windows 一键构建打包（三个 DLL + 三套 .def/.lib/.h + lang + lerf.dll）
├── build.sh            # Linux 一键构建打包（BFText + 三个 .so + 三个 .h + lang）
├── src/
│   ├── lib.rs          # 核心：compile / to_ir_text / parse_ir（含单元测试）
│   ├── conlib.rs       # 控制台 lib：两个 jmp 跳板 + 两个地址槽（随镜像打包）
│   ├── ffi.rs          # BF-IR.dll 的 C ABI（3 个函数）
│   ├── cli.rs          # 控制台模式（文案走 LERF）
│   ├── mc.rs           # Chunk / assemble_chunks / link_with / 执行（手写 x86-64 编码）
│   ├── coff.rs         # 标准 COFF（Windows x64 目标文件）读写：.text / .bfmeta / REL32 / 符号表
│   ├── obj.rs          # .o 目录与 .bfx 镜像（编解码 / 目录 / 打包 / 运行）
│   ├── gui.rs          # Win32 图形模式（5 个按钮，三处落盘）
│   ├── lang.rs         # LERF 读取层：init/t/fmt/code + 内置英文兜底
│   ├── lerf.rs         # LERF 规范解析器（parse_str/parse_bytes/parse_file/lookup + 14 项测试）
│   └── main.rs         # 模式分派 + AttachConsole
├── irmc/               # IRMC.dll 的 crate（IR → OBJ）
├── mcrt/               # MCRT.dll 的 crate（OBJ → BFX + 运行）
├── lang/
│   ├── en.lerf         # 英文文案（86 键）
│   └── zh.lerf         # 中文文案（86 键，ID 与英文一致）
├── include/BF-IR.h
├── tools/gui-pass.ps1  # 抓图 + 点按钮的验证脚本（截图用，不参与构建）
├── tests/samples/      # 19 个 .bf 样本
├── shot-1..6-*.png     # 英文：Compile / Assemble / Pack&Run / 控制台 / Help / Clear
├── shot-zh-1..6-*.png  # 中文：同上
└── dist/               # 交付产物：dist\ 是 Windows 版，dist/linux/ 是 Linux 版
    ├── BFText.exe / BF-IR.dll / IRMC.dll / MCRT.dll …
    └── linux/          # BFText / libBF-IR.so / libIRMC.so / libMCRT.so / lang/
                        #（IR/ OBJ/ MC/ 都是运行时生成的目录）
```

## 下一步

1. 图形界面里加语言下拉框（现在只认 `BFIR_LANG` 环境变量）
2. 补更多语言：复制 `en.lerf` 改名为 `<code>.lerf`，翻译值即可，ID 不用动
3. `.bfx` 旁边落一份反汇编清单（现在只有裸机器码）
4. `[<]` 这种「空循环体 + 只移动指针」的写法目前跑不完（`>` `<` 不产生指令、只累加偏移，
   循环体为空时等于原地重判同一格）——要支持就得让指针移动在需要时也落一条指令

不做的事（已定）：

- **不做 IR 层面的优化**：乘加模式识别（`[- >+<]`）、`Base` 批量搬移、公共子表达式之类一律不做。IR 的定位是"能一一对上的汇编"，一条 IR 对应一段源码动作，能看懂、能核对，比条数少重要。
- **不做 IR 层面的机器码优化**：寄存器分配、常量折叠、循环强度削减一律不做。机器码要"一条 IR 一段码"，能对着 IR 读机器码；体积和速度让位给可核对性。
- **不做 `.o` 的合并**：一条 IR 就是一个目标文件，不打包成"一个模块一个 .o"。
