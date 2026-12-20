#pragma once
/* IRMC.dll ? IR text -> object files (.bfo, one per instruction).
   All strings are UTF-8. Free error strings with irmc_free(). */
#ifdef __cplusplus
extern "C" {
#endif
__declspec(dllimport) const char* __cdecl irmc_version(void);
__declspec(dllimport) int  __cdecl irmc_emit(const char* ir, const char* out_dir, char** out_err);
__declspec(dllimport) int  __cdecl irmc_obj_count(const char* dir);
__declspec(dllimport) void __cdecl irmc_free(char* p);
#ifdef __cplusplus
}
#endif
