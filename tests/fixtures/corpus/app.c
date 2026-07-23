#include <string.h>
int f(char *src) {
    char dst[16];
    strcpy(dst, src);
    strncpy(dst, src, sizeof(src));
    char *p = malloc(10);
    system(src);
    gets(dst);
    return 0;
}
