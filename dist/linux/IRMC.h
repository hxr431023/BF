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
