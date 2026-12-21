#!/usr/bin/env bash
# 在 Linux 上构建整条流水线（对应 build.ps1 的 Windows 版）：
#   dist/linux/BFText         命令行前端（Linux 没有图形界面）
#   dist/linux/libBF-IR.so    BF  -> IR      （bfc_version / bfc_compile / bfc_free）
#   dist/linux/libIRMC.so     IR  -> OBJ     （一条 IR 一个 .o）
#   dist/linux/libMCRT.so     OBJ -> BFX     （打包 + 运行）
#
# 用法： ./build.sh           （需要 cargo 在 PATH 里）
set -euo pipefail
cd "$(dirname "$0")"

echo '[1/4] cargo build --release --workspace'
cargo build --release --workspace

echo '[2/4] 收集产物到 dist/linux/'
out=dist/linux
mkdir -p "$out/lang" "$out/IR" "$out/OBJ" "$out/MC"

cp target/release/bftext        "$out/BFText"
cp target/release/libbf_ir.so   "$out/libBF-IR.so"
cp target/release/libirmc.so    "$out/libIRMC.so"
cp target/release/libmcrt.so    "$out/libMCRT.so"
cp lang/*.lerf                  "$out/lang/"
cp include/BF-IR.h              "$out/BF-IR.h"
chmod +x "$out/BFText"

echo '[3/4] 生成 IRMC.h / MCRT.h（Linux 版，没有 __declspec）'
cat > "$out/IRMC.h" <<'EOF'
#pragma once
/* libIRMC.so — IR text -> object files (.o, one per instruction).
   All strings are UTF-8. Free error strings with irmc_free(). */
#ifdef __cplusplus
extern "C" {
#endif
const char* irmc_version(void);
int  irmc_emit(const char* ir, const char* out_dir, char** out_err);
int  irmc_obj_count(const char* dir);
void irmc_free(char* p);
#ifdef __cplusplus
}
#endif
EOF

cat > "$out/MCRT.h" <<'EOF'
#pragma once
/* libMCRT.so — object files -> .bfx image (link) and run.
   All strings are UTF-8. Free error strings with mcrt_free(). */
#ifdef __cplusplus
extern "C" {
#endif
const char* mcrt_version(void);
int  mcrt_pack(const char* obj_dir, const char* out_file, char** out_err);
int  mcrt_run_file(const char* image_file, char** out_err);
int  mcrt_run_dir(const char* obj_dir, char** out_err);
void mcrt_free(char* p);
#ifdef __cplusplus
}
#endif
EOF

echo '[4/4] 目录结构'
echo ''
echo '=== dist/linux ==='
ls -l "$out"
echo ''
echo "运行： $out/BFText <file.bf> --run"
echo "链接： cc app.c -L$out -lBF-IR -Wl,-rpath,'\$ORIGIN'"
