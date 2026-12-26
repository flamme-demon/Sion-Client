/*
 * Wall clock of the test process only; no system change. This library is never
 * part of the server package. Monotonic clocks and timers stay those of the
 * system.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdlib.h>
#include <time.h>

int clock_gettime(clockid_t kind, struct timespec *value) {
    int (*original)(clockid_t, struct timespec *) = dlsym(RTLD_NEXT, "clock_gettime");
    if (!original) { errno = ENOSYS; return -1; }
    int result = original(kind, value);
    if (result == 0 && kind == CLOCK_REALTIME) {
        const char *offset = getenv("SION_TEST_CLOCK_SECONDS");
        if (offset) value->tv_sec += strtoll(offset, NULL, 10);
    }
    return result;
}
