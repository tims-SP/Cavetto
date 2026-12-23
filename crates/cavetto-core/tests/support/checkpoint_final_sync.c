/* Test-only, Linux. Fail exactly one directory fsync after the armed
 * terminal candidate exists and its pending name has been removed. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int inject_final_sync(int fd)
{
    const char *root = getenv("CAVETTO_TEST_CHECKPOINT_FINAL_SYNC");
    char config[PATH_MAX], candidate[PATH_MAX], fd_path[64], observed[PATH_MAX];
    char pending[NAME_MAX + 1], hit[PATH_MAX], prefix[PATH_MAX];
    struct stat metadata;
    if (root == NULL ||
        snprintf(config, sizeof(config), "%s/armed", root) >= (int)sizeof(config))
        return 0;

    FILE *armed = fopen(config, "r");
    if (armed == NULL)
        return 0;
    int read_arm = fgets(candidate, sizeof(candidate), armed) != NULL;
    fclose(armed);
    int prefix_len = snprintf(prefix, sizeof(prefix), "%s/tasks/consumer-checkpoints/", root);
    if (!read_arm || prefix_len < 0 || prefix_len >= (int)sizeof(prefix) ||
        strncmp(candidate, prefix, (size_t)prefix_len) != 0)
        return 0;

    char *name = strrchr(candidate, '/');
    if (name == NULL)
        return 0;
    *name++ = '\0';
    snprintf(fd_path, sizeof(fd_path), "/proc/self/fd/%d", fd);
    ssize_t length = readlink(fd_path, observed, sizeof(observed) - 1);
    if (length < 0)
        return 0;
    observed[length] = '\0';

    if (strcmp(observed, candidate) != 0 ||
        fstatat(fd, name, &metadata, AT_SYMLINK_NOFOLLOW) != 0 ||
        !S_ISREG(metadata.st_mode) ||
        snprintf(pending, sizeof(pending), "%s-pending", name) >= (int)sizeof(pending) ||
        fstatat(fd, pending, &metadata, AT_SYMLINK_NOFOLLOW) == 0 || errno != ENOENT)
        return 0;

    if (snprintf(hit, sizeof(hit), "%s/fault-hit", root) >= (int)sizeof(hit))
        return 0;
    int recorded = open(hit, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (recorded < 0)
        return 0;
    close(recorded);
    return 1;
}

int fsync(int fd)
{
    if (inject_final_sync(fd)) {
        errno = EIO;
        return -1;
    }
    int (*real_fsync)(int) = dlsym(RTLD_NEXT, "fsync");
    if (real_fsync == NULL) {
        errno = ENOSYS;
        return -1;
    }
    return real_fsync(fd);
}
