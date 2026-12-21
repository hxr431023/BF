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
