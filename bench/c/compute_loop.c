#include <stdio.h>
#include <stdint.h>

int main(void) {
    int64_t x = 1234567;
    int64_t total = 0;
    for (int64_t i = 0; i < 5000000; i++) {
        x = (x * 1103515245 + 12345) % 2147483647;
        total += x;
    }
    printf("%lld\n", (long long)total);
    return 0;
}
