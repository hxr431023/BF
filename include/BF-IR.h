/* BF-IR.h — BF-IR.dll 的 C 接口
 *
 * 这是一个纯编译器：BF 源码 -> 文本 IR。
 * 不提供执行接口（不跑程序、不产生输出字节）。
 *
 * 编译产物：BF-IR.dll（64 位）
 * 调用方式：
 *   1) 动态加载：LoadLibraryW(L"BF-IR.dll") + GetProcAddress
 *   2) 隐式链接：cl app.c BF-IR.lib      （BF-IR.dll 需在 exe 同目录或 PATH）
 *   3) .NET：    [DllImport("BF-IR.dll")] 声明下面这些函数
 *
 * 内存规则：
 *   bfc_compile 返回的字符串用 bfc_free 释放
 *   bfc_version 返回静态内存，不要释放
 *
 * 文本编码：所有 char* 一律 UTF-8（不是系统 ANSI 代码页）。
 *   C++:   std::string(ptr) 直接可用
 *   .NET:  Encoding.UTF8.GetString(bytes)（不要用 PtrToStringAnsi 读中文）
 */

#ifndef BF_IR_H
#define BF_IR_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* 版本字符串，静态内存，无需释放 */
const char* bfc_version(void);

/* BF 源码 -> 文本 IR
 * 入参：src/src_len 为源码字节（不需要 NUL 结尾）
 * 出参：成功返回 0，*out_ir 收到新分配的 C 字符串（bfc_free 释放）
 *       失败返回 1，*out_err 收到错误信息
 * out_ir / out_err 允许传 NULL
 */
int32_t bfc_compile(const uint8_t* src,
                    size_t src_len,
                    char** out_ir,
                    char** out_err);

/* 释放 bfc_compile 返回的字符串 */
void bfc_free(char* p);

#ifdef __cplusplus
}
#endif

#endif /* BF_IR_H */
