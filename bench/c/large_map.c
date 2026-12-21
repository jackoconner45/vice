#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

int main(int argc, char **argv) {
    int64_t n = argc > 1 ? atoll(argv[1]) : 500;
    char *keys = malloc((size_t)n * 24);
    int64_t *vals = malloc((size_t)n * sizeof(int64_t));
    if (!keys || !vals) return 2;
    int64_t len = 0;
    for (int64_t i = 0; i < n; i++) {
        char key[24];
        snprintf(key, sizeof(key), "%lld", (long long)i);
        int64_t found = -1;
        for (int64_t j = 0; j < len; j++) {
            if (strcmp(keys + j * 24, key) == 0) {
                found = j;
                break;
            }
        }
        if (found < 0) found = len++;
        strcpy(keys + found * 24, key);
        vals[found] = i * 3;
    }
    int64_t total = 0;
    for (int64_t i = 0; i < n; i++) {
        char key[24];
        snprintf(key, sizeof(key), "%lld", (long long)i);
        for (int64_t j = 0; j < len; j++) {
            if (strcmp(keys + j * 24, key) == 0) {
                total += vals[j];
                break;
            }
        }
    }
    printf("%lld\n%lld\n", (long long)total, (long long)len);
    free(keys);
    free(vals);
    return 0;
}
