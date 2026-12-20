#pragma once
/* MCRT.dll ? object files -> .bfx image (link) and run.
   All strings are UTF-8. Free error strings with mcrt_free(). */
#ifdef __cplusplus
extern "C" {
#endif
__declspec(dllimport) const char* __cdecl mcrt_version(void);
__declspec(dllimport) int  __cdecl mcrt_pack(const char* obj_dir, const char* out_file, char** out_err);
__declspec(dllimport) int  __cdecl mcrt_run_file(const char* image_file, char** out_err);
__declspec(dllimport) int  __cdecl mcrt_run_dir(const char* obj_dir, char** out_err);
__declspec(dllimport) void __cdecl mcrt_free(char* p);
#ifdef __cplusplus
}
#endif
