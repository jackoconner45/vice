#include <stdio.h>
#include <stdlib.h>
typedef struct Tree { long v; struct Tree *l; struct Tree *r; } Tree;
static Tree *build(long depth, long seed) {
    if (depth == 0) return NULL;
    Tree *n = malloc(sizeof(Tree));
    n->v = depth + seed;
    n->l = build(depth - 1, seed + 1);
    n->r = build(depth - 1, seed + 2);
    return n;
}
static long fold(Tree *t) {
    if (!t) return 0;
    return t->v + fold(t->l) + fold(t->r);
}
static void free_tree(Tree *t) {
    if (!t) return;
    free_tree(t->l);
    free_tree(t->r);
    free(t);
}
int main(void) {
    Tree *t = build(20, 0);
    long total = fold(t);
    free_tree(t);
    printf("%ld\n", total);
    return 0;
}
