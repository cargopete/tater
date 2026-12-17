/* C ABI for the tato checker (build tato with --features ffi). Unstable until 1.0. */
#ifndef TATO_H
#define TATO_H

#ifdef __cplusplus
extern "C" {
#endif

/* Check `src` and return `tato check --json` NDJSON with "<embedded>" as the file name.
   Free the result with tato_free(). Returns NULL if src is NULL or not valid UTF-8. */
char *tato_check_json(const char *src);

/* Like tato_check_json(), reporting `file` as the file name (use the base name to match
   `tato check --json`). Free the result with tato_free(). */
char *tato_check_json_file(const char *file, const char *src);

/* Free a string returned by tato_check_json() or tato_check_json_file(). NULL is a no-op. */
void tato_free(char *s);

/* Allocate `len` bytes for a source string (include the NUL terminator) in Wasm linear memory. */
unsigned char *tato_alloc(unsigned long len);

/* Free a buffer returned by tato_alloc(). */
void tato_dealloc(unsigned char *ptr, unsigned long len);

#ifdef __cplusplus
}
#endif

#endif
