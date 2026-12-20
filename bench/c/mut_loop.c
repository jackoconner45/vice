#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct { char *k; long v; } Entry;
typedef struct { Entry *e; long len, cap; } Map;
static void insert(Map *m, const char *k, long v) {
    for (long i = 0; i < m->len; i++) {
        if (strcmp(m->e[i].k, k) == 0) { m->e[i].v = v; return; }
    }
    if (m->len == m->cap) {
        m->cap = m->cap ? m->cap * 2 : 4;
        m->e = realloc(m->e, sizeof(Entry) * (size_t)m->cap);
    }
    m->e[m->len].k = strdup(k);
    m->e[m->len].v = v;
    m->len++;
}
static int get(Map *m, const char *k, long *out) {
    for (long i = 0; i < m->len; i++) {
        if (strcmp(m->e[i].k, k) == 0) { *out = m->e[i].v; return 1; }
    }
    return 0;
}
int main(void) {
    long cap = 65536, len = 0, total = 0;
    long *v = malloc(sizeof(long) * (size_t)cap);
    for (long i = 0; i < 1000000; i++) {
        if (len == cap) { cap *= 2; v = realloc(v, sizeof(long) * (size_t)cap); }
        v[len++] = i;
    }
    for (long i = 0; i < 1000000; i++) {
        long idx = i % 65536;
        v[idx] = i;
        total += v[idx];
    }
    Map m = {0};
    for (long j = 0; j < 200000; j++) {
        char key[32];
        snprintf(key, sizeof(key), "%ld", j % 64);
        long old;
        if (get(&m, key, &old)) insert(&m, key, old + 1);
        else insert(&m, key, 1);
    }
    printf("%ld\n", len);
    printf("%ld\n", m.len);
    printf("%ld\n", total % 1000000);
    free(v);
    for (long i = 0; i < m.len; i++) free(m.e[i].k);
    free(m.e);
    return 0;
}
