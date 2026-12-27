/* Loaded before the C library by tests/update.rs, tests/journal.rs and tests/alone.rs, to have a disk that
 * fails.
 *
 * KANZ_FAULT_READ=3     the third read of the budget file fails, and no other
 * KANZ_FAULT_FULL=3     from the third write in KANZ_FAULT_DIR on, the disk is full
 * KANZ_FAULT_FULL_WHILE=/tmp/full
 *                       the disk is full in KANZ_FAULT_DIR for as long as this file is there
 * KANZ_FAULT_UNLINK=3   the program is killed as it removes the -journal of the budget the third time.
 *                       What SQLite wrote is in the file by then, and is taken back at the next start
 * KANZ_FAULT_POWER=3    the power goes at the third step of writing the file that KANZ_FAULT_FILE names,
 *                       such as kanz.toml: what was not brought to the disk by then is lost
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define NEXT(name) ((__typeof__(&name))dlsym(RTLD_NEXT, #name))

static atomic_long reads, writes, unlinks, steps;
static atomic_int is_on_the_disk, is_in_its_place;

static int comes(const char *name, atomic_long *count, int stays) {
    const char *at = getenv(name);
    if (!at) return 0;
    long now = atomic_fetch_add(count, 1) + 1;
    return stays ? now >= atol(at) : now == atol(at);
}

static const char *path_of(int fd, char *path, size_t size) {
    char link[64];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t length = readlink(link, path, size - 1);
    path[length < 0 ? 0 : length] = 0;
    return path;
}

static int bad_read(int fd) {
    char path[4096];
    const char *name = getenv("KANZ_FAULT_READ") ? strrchr(path_of(fd, path, sizeof path), '/') : 0;
    if (!name || strcmp(name, "/kanz.db") || !comes("KANZ_FAULT_READ", &reads, 0)) return 0;
    errno = EIO;
    return 1;
}

static int full_at(const char *path) {
    const char *folder = getenv("KANZ_FAULT_DIR");
    if (!folder || strncmp(path, folder, strlen(folder))) return 0;
    const char *file = getenv("KANZ_FAULT_FULL_WHILE");
    int is_full = file ? !access(file, F_OK) : comes("KANZ_FAULT_FULL", &writes, 1);
    if (!is_full) return 0;
    errno = ENOSPC;
    return 1;
}

static int full(int fd) {
    char path[4096];
    int is_asked = getenv("KANZ_FAULT_FULL") || getenv("KANZ_FAULT_FULL_WHILE");
    return is_asked && full_at(path_of(fd, path, sizeof path));
}

/* The file, or the one beside it that is to take its place. */
static int is_the_file(const char *path) {
    const char *file = getenv("KANZ_FAULT_FILE"), *name = strrchr(path, '/');
    if (!file || !name || !getenv("KANZ_FAULT_POWER")) return 0;
    size_t stem = strcspn(file, ".") + 1;
    return !strcmp(name + 1, file) || (!strncmp(name + 1, file, stem) && !strcmp(name + 1 + stem, "making"));
}

static void step(const char *path) {
    if (!comes("KANZ_FAULT_POWER", &steps, 0)) return;
    if (!is_on_the_disk && truncate(path, 0)) _exit(1);
    _exit(9);
}

ssize_t read(int fd, void *to, size_t size) {
    return bad_read(fd) ? -1 : NEXT(read)(fd, to, size);
}
ssize_t pread(int fd, void *to, size_t size, off_t at) {
    return bad_read(fd) ? -1 : NEXT(pread)(fd, to, size, at);
}
ssize_t pread64(int fd, void *to, size_t size, off64_t at) {
    return bad_read(fd) ? -1 : NEXT(pread64)(fd, to, size, at);
}
ssize_t write(int fd, const void *from, size_t size) {
    char path[4096];
    if (getenv("KANZ_FAULT_POWER") && is_the_file(path_of(fd, path, sizeof path))) {
        is_on_the_disk = 0;
        step(path);
        ssize_t written = NEXT(write)(fd, from, size);
        step(path);
        return written;
    }
    return full(fd) ? -1 : NEXT(write)(fd, from, size);
}
int fsync(int fd) {
    char path[4096];
    int done = NEXT(fsync)(fd);
    if (!getenv("KANZ_FAULT_POWER")) return done;
    if (is_the_file(path_of(fd, path, sizeof path))) {
        is_on_the_disk = 1;
        step(path);
    } else if (is_in_its_place) {
        step(path);
    }
    return done;
}
ssize_t pwrite(int fd, const void *from, size_t size, off_t at) {
    return full(fd) ? -1 : NEXT(pwrite)(fd, from, size, at);
}
ssize_t pwrite64(int fd, const void *from, size_t size, off64_t at) {
    return full(fd) ? -1 : NEXT(pwrite64)(fd, from, size, at);
}
int unlink(const char *path) {
    const char *name = strrchr(path, '/');
    if (name && !strcmp(name, "/kanz.db-journal") && comes("KANZ_FAULT_UNLINK", &unlinks, 0)) _exit(9);
    return NEXT(unlink)(path);
}
int mkdir(const char *path, mode_t mode) {
    return full_at(path) ? -1 : NEXT(mkdir)(path, mode);
}
int linkat(int from_folder, const char *from, int to_folder, const char *to, int flags) {
    return full_at(to) ? -1 : NEXT(linkat)(from_folder, from, to_folder, to, flags);
}
int rename(const char *from, const char *to) {
    if (is_the_file(to)) {
        int done = NEXT(rename)(from, to);
        is_in_its_place = 1;
        step(to);
        return done;
    }
    return full_at(to) ? -1 : NEXT(rename)(from, to);
}
