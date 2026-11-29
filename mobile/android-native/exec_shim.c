/*
 * Ichioshi's exec shim, preloaded into the game runtime's processes (Wine,
 * wineserver, …) on Android.
 *
 * Android 10 and later won't execve() a program from an app's own data
 * (W^X): the runtime's programs are started through the system's linker
 * instead ("/system/bin/linker64 <program> <args>"). The first one is
 * started that way by the app; this shim does the same for every program
 * they start in turn (execve and the exec/posix_spawn family), and answers
 * "/proc/self/exe" with the program's own path rather than the linker's
 * (Wine finds its files beside itself). GameNative does this with a
 * closed-source library of its own; this one is Ichioshi's, GPL-3.0.
 *
 * ICHIOSHI_SELF_EXE: the running program's path (set for each one started).
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#ifndef LINKER
#define LINKER "/system/bin/linker64"
#endif
#define SELF "ICHIOSHI_SELF_EXE"

extern char **environ;

/* Whether `path` is an ELF program in an app's own data (or shared
 * storage), which has to go through the linker. Only position-independent
 * ones (ET_DYN): the linker refuses others (Wine's preloader), which are
 * left to execve, whose failure Wine copes with (it runs itself instead). */
static int needs_linker(const char *path) {
    if (!path || path[0] != '/') return 0;
#ifdef TEST_PREFIX
    /* (Tests: programs under TEST_PREFIX stand in for an app's data.) */
    if (strncmp(path, TEST_PREFIX, strlen(TEST_PREFIX)) != 0) return 0;
#else
    if (strncmp(path, "/data/", 6) != 0 && strncmp(path, "/storage/", 9) != 0
        && strncmp(path, "/sdcard/", 8) != 0)
        return 0;
    if (strncmp(path, "/data/app/", 10) == 0) return 0; /* (the APK's own libraries run) */
#endif
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return 0;
    unsigned char head[18] = {0};
    ssize_t n = read(fd, head, sizeof head);
    close(fd);
    if (n != (ssize_t)sizeof head) return 0;
    if (head[0] != 0x7f || head[1] != 'E' || head[2] != 'L' || head[3] != 'F') return 0;
    /* e_type (little-endian): 3 is ET_DYN. */
    return head[16] == 3 && head[17] == 0;
}

/* A program's path, as PATH finds it (execvp's way). */
static const char *find_in_path(const char *file, char *buf, size_t size) {
    if (!file || strchr(file, '/')) return file;
    const char *path = getenv("PATH");
    if (!path) return file;
    while (*path) {
        const char *end = strchr(path, ':');
        size_t len = end ? (size_t)(end - path) : strlen(path);
        if (len + 1 + strlen(file) + 1 <= size) {
            memcpy(buf, path, len);
            buf[len] = '/';
            strcpy(buf + len + 1, file);
            if (access(buf, F_OK) == 0) return buf;
        }
        if (!end) break;
        path = end + 1;
    }
    return file;
}

static int count(char *const v[]) {
    int n = 0;
    while (v && v[n]) n++;
    return n;
}

/* argv for the linker: LINKER, the program, its arguments (after argv[0]). */
static char **linker_argv(const char *path, char *const argv[]) {
    int n = count(argv);
    char **out = calloc(n + 3, sizeof(char *));
    if (!out) return NULL;
    out[0] = (char *)LINKER;
    out[1] = (char *)path;
    for (int i = 1; i < n; i++) out[i + 1] = argv[i];
    return out;
}

/* envp with ICHIOSHI_SELF_EXE set to `self` (none: taken out). */
static char **with_self(char *const envp[], const char *self) {
    int n = count(envp);
    char **out = calloc(n + 2, sizeof(char *));
    if (!out) return NULL;
    int j = 0;
    for (int i = 0; i < n; i++) {
        if (strncmp(envp[i], SELF "=", sizeof(SELF)) == 0) continue;
        out[j++] = envp[i];
    }
    if (self) {
        size_t len = sizeof(SELF) + 1 + strlen(self);
        char *v = malloc(len);
        if (v) {
            strcpy(v, SELF "=");
            strcat(v, self);
            out[j++] = v;
        }
    }
    out[j] = NULL;
    return out;
}

typedef int (*execve_t)(const char *, char *const[], char *const[]);
typedef int (*spawn_t)(pid_t *, const char *, const posix_spawn_file_actions_t *,
                       const posix_spawnattr_t *, char *const[], char *const[]);

/* A program started through the linker explicitly ("linker64 <program>
 * …", as Wine starts wineserver): the program, for /proc/self/exe. */
static const char *linked_program(const char *path, char *const argv[], char *resolved) {
    if (!path || strcmp(path, LINKER) != 0 || !argv || !argv[0] || !argv[1] || argv[1][0] != '/')
        return NULL;
    return realpath(argv[1], resolved) ? resolved : argv[1];
}

static int run(const char *path, char *const argv[], char *const envp[]) {
    static execve_t real;
    if (!real) real = (execve_t)dlsym(RTLD_NEXT, "execve");
    char linked[PATH_MAX];
    const char *program = linked_program(path, argv, linked);
    if (program) {
        char **e = with_self(envp, program);
        return real(path, argv, e ? e : envp);
    }
    if (needs_linker(path)) {
        char resolved[PATH_MAX];
        const char *self = realpath(path, resolved) ? resolved : path;
        char **a = linker_argv(self, argv);
        char **e = with_self(envp, self);
        if (a && e) return real(LINKER, a, e);
    }
    char **e = with_self(envp, NULL);
    return real(path, argv, e ? e : envp);
}

int execve(const char *path, char *const argv[], char *const envp[]) {
    return run(path, argv, envp);
}

int execv(const char *path, char *const argv[]) {
    return run(path, argv, environ);
}

int execvpe(const char *file, char *const argv[], char *const envp[]) {
    char buf[PATH_MAX];
    return run(find_in_path(file, buf, sizeof buf), argv, envp);
}

int execvp(const char *file, char *const argv[]) {
    return execvpe(file, argv, environ);
}

static char **gather(const char *first, va_list ap, char ***envp_out) {
    int cap = 16, n = 0;
    char **v = malloc(cap * sizeof(char *));
    if (!v) return NULL;
    v[n++] = (char *)first;
    for (;;) {
        char *s = va_arg(ap, char *);
        if (n + 1 >= cap) {
            cap *= 2;
            char **w = realloc(v, cap * sizeof(char *));
            if (!w) return NULL;
            v = w;
        }
        v[n++] = s;
        if (!s) break;
    }
    if (envp_out) *envp_out = va_arg(ap, char **);
    return v;
}

int execl(const char *path, const char *arg, ...) {
    va_list ap;
    va_start(ap, arg);
    char **v = gather(arg, ap, NULL);
    va_end(ap);
    if (!v) return errno = ENOMEM, -1;
    return run(path, v, environ);
}

int execle(const char *path, const char *arg, ...) {
    va_list ap;
    va_start(ap, arg);
    char **envp = NULL;
    char **v = gather(arg, ap, &envp);
    va_end(ap);
    if (!v) return errno = ENOMEM, -1;
    return run(path, v, envp);
}

int execlp(const char *file, const char *arg, ...) {
    va_list ap;
    va_start(ap, arg);
    char **v = gather(arg, ap, NULL);
    va_end(ap);
    if (!v) return errno = ENOMEM, -1;
    char buf[PATH_MAX];
    return run(find_in_path(file, buf, sizeof buf), v, environ);
}

static int spawn(const char *sym, pid_t *pid, const char *path,
                 const posix_spawn_file_actions_t *fa, const posix_spawnattr_t *attr,
                 char *const argv[], char *const envp[]) {
    spawn_t real = (spawn_t)dlsym(RTLD_NEXT, sym);
    if (!real) return ENOSYS;
    char buf[PATH_MAX];
    const char *found = strcmp(sym, "posix_spawnp") == 0 ? find_in_path(path, buf, sizeof buf) : path;
    if (needs_linker(found)) {
        char resolved[PATH_MAX];
        const char *self = realpath(found, resolved) ? resolved : found;
        char **a = linker_argv(self, argv);
        char **e = with_self(envp ? envp : environ, self);
        spawn_t plain = (spawn_t)dlsym(RTLD_NEXT, "posix_spawn");
        if (a && e && plain) return plain(pid, LINKER, fa, attr, a, e);
    }
    char linked[PATH_MAX];
    const char *program = linked_program(found, argv, linked);
    char **e = with_self(envp ? envp : environ, program);
    return real(pid, path, fa, attr, argv, e ? e : envp);
}

int posix_spawn(pid_t *pid, const char *path, const posix_spawn_file_actions_t *fa,
                const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    return spawn("posix_spawn", pid, path, fa, attr, argv, envp);
}

int posix_spawnp(pid_t *pid, const char *file, const posix_spawn_file_actions_t *fa,
                 const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    return spawn("posix_spawnp", pid, file, fa, attr, argv, envp);
}

/* "/proc/self/exe": the program, not the linker it runs through. */
static int is_self_exe(const char *path) {
    return path && (strcmp(path, "/proc/self/exe") == 0);
}

static ssize_t self_exe(char *buf, size_t size) {
    const char *self = getenv(SELF);
    if (!self || !*self) self = getenv("REDIRECT_EXEC__PROC_SELF_EXE");
    if (!self || !*self) return -1;
    size_t len = strlen(self);
    if (len > size) len = size;
    memcpy(buf, self, len);
    return (ssize_t)len;
}

ssize_t readlink(const char *path, char *buf, size_t size) {
    static ssize_t (*real)(const char *, char *, size_t);
    if (!real) real = dlsym(RTLD_NEXT, "readlink");
    if (is_self_exe(path)) {
        ssize_t n = self_exe(buf, size);
        if (n >= 0) return n;
    }
    return real(path, buf, size);
}

ssize_t readlinkat(int dirfd, const char *path, char *buf, size_t size) {
    static ssize_t (*real)(int, const char *, char *, size_t);
    if (!real) real = dlsym(RTLD_NEXT, "readlinkat");
    if (is_self_exe(path)) {
        ssize_t n = self_exe(buf, size);
        if (n >= 0) return n;
    }
    return real(dirfd, path, buf, size);
}

char *realpath(const char *path, char *resolved) {
    static char *(*real)(const char *, char *);
    if (!real) real = dlsym(RTLD_NEXT, "realpath");
    if (is_self_exe(path) && getenv(SELF) && *getenv(SELF)) {
        return real(getenv(SELF), resolved);
    }
    return real(path, resolved);
}
