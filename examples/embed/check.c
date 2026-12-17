/* Check a file with the embedded checker and print the same NDJSON as `tato check --json`.
 *
 * Build (from the repository root):
 *   cargo build --release --features ffi
 *   cc -I examples/embed examples/embed/check.c target/release/libtato.a \
 *      -lpthread -ldl -lm -o target/embed-check
 *   ./target/embed-check tests/golden/shop.tato
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "tato.h"

static char *read_file(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        return NULL;
    }
    if (fseek(f, 0, SEEK_END) != 0) {
        fclose(f);
        return NULL;
    }
    long size = ftell(f);
    if (size < 0 || fseek(f, 0, SEEK_SET) != 0) {
        fclose(f);
        return NULL;
    }
    char *buf = malloc((size_t)size + 1);
    if (!buf) {
        fclose(f);
        return NULL;
    }
    size_t got = fread(buf, 1, (size_t)size, f);
    fclose(f);
    if (got != (size_t)size) {
        free(buf);
        return NULL;
    }
    buf[size] = '\0';
    return buf;
}

static const char *base_name(const char *path) {
    const char *slash = strrchr(path, '/');
    return slash ? slash + 1 : path;
}

/* True when the NDJSON's last summary line says the program checked clean. */
static int summary_ok(const char *ndjson) {
    const char *p = ndjson, *last = NULL;
    while ((p = strstr(p, "{\"summary\":")) != NULL) {
        last = p;
        p++;
    }
    return last && strstr(last, "\"ok\":true") != NULL;
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: %s <file.tato>\n", argv[0]);
        return 2;
    }
    char *src = read_file(argv[1]);
    if (!src) {
        fprintf(stderr, "cannot read %s\n", argv[1]);
        return 2;
    }
    char *out = tato_check_json_file(base_name(argv[1]), src);
    free(src);
    if (!out) {
        fprintf(stderr, "tato: cannot check %s\n", argv[1]);
        return 2;
    }
    fputs(out, stdout);
    int code = summary_ok(out) ? 0 : 1;
    tato_free(out);
    return code;
}
