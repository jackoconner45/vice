#include <stdio.h>
#include <stdlib.h>
typedef struct Node { long v; struct Node *next; } Node;
int main(void) {
    Node *list = NULL;
    for (long i = 0; i < 1000000; i++) {
        Node *n = malloc(sizeof(Node));
        n->v = i; n->next = list; list = n;
    }
    long total = 0;
    for (Node *c = list; c; ) {
        Node *next = c->next;
        total += c->v;
        free(c);
        c = next;
    }
    printf("%ld\n", total);
    return 0;
}
