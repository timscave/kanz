/* Loaded before the C library by `two-machines.sh`, for a disk that is slower than the one that is there: each
 * wait for the disk takes KANZ_SLOW_DISK milliseconds more. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <unistd.h>

#define NEXT(name) ((__typeof__(&name))dlsym(RTLD_NEXT, #name))

static void waits(void) {
    const char *more = getenv("KANZ_SLOW_DISK");
    if (more) usleep((useconds_t)atol(more) * 1000);
}

int fsync(int fd) {
    waits();
    return NEXT(fsync)(fd);
}
int fdatasync(int fd) {
    waits();
    return NEXT(fdatasync)(fd);
}
