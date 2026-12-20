#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(void) {
    int n = 200000;
    char **parts = malloc(sizeof(char *) * n);
    for (int i = 0; i < n; i++) {
        char buf[32];
        int len = snprintf(buf, sizeof(buf), "%d", i);
        parts[i] = malloc((size_t)len + 1);
        memcpy(parts[i], buf, (size_t)len + 1);
    }
    size_t total = 0;
    for (int i = 0; i < n; i++) total += strlen(parts[i]);
    if (n > 1) total += (size_t)(n - 1);
    char *joined = malloc(total + 1);
    size_t at = 0;
    for (int i = 0; i < n; i++) {
        size_t l = strlen(parts[i]);
        memcpy(joined + at, parts[i], l); at += l;
        if (i + 1 < n) joined[at++] = ',';
    }
    joined[at] = 0;
    printf("%zu\n", strlen(joined));
    printf("%s\n", strcmp(joined, "") == 0 ? "true" : "false");
    for (int i = 0; i < n; i++) free(parts[i]);
    free(parts);
    free(joined);
    return 0;
}
