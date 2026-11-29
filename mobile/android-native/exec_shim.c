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
 *
 * It also lets setlocale() take any locale (see there): a Japanese game's
 * Wine runs in Japan's locale.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <locale.h>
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
typedef ssize_t (*readlink_t)(const char *, char *, size_t);
typedef ssize_t (*readlinkat_t)(int, const char *, char *, size_t);
typedef char *(*realpath_t)(const char *, char *);
typedef char *(*setlocale_t)(int, const char *);

/* The C library's own functions, found once, when this is loaded. Not at
 * their first use: that's often in a process just forked (Wine forks, then
 * execs), where dlsym() takes the dynamic linker's lock, and a lock another
 * thread held at the fork (the controller shim's threads run in every
 * process) is held there forever: the process hangs. */
static execve_t real_execve;
static spawn_t real_posix_spawn, real_posix_spawnp;
static readlink_t real_readlink;
static readlinkat_t real_readlinkat;
static realpath_t real_realpath;
static setlocale_t real_setlocale;

__attribute__((constructor)) static void find_real(void) {
    real_execve = (execve_t)dlsym(RTLD_NEXT, "execve");
    real_posix_spawn = (spawn_t)dlsym(RTLD_NEXT, "posix_spawn");
    real_posix_spawnp = (spawn_t)dlsym(RTLD_NEXT, "posix_spawnp");
    real_readlink = (readlink_t)dlsym(RTLD_NEXT, "readlink");
    real_readlinkat = (readlinkat_t)dlsym(RTLD_NEXT, "readlinkat");
    real_realpath = (realpath_t)dlsym(RTLD_NEXT, "realpath");
    real_setlocale = (setlocale_t)dlsym(RTLD_NEXT, "setlocale");
}

/* A program started through the linker explicitly ("linker64 <program>
 * …", as Wine starts wineserver): the program, for /proc/self/exe. */
static const char *linked_program(const char *path, char *const argv[], char *resolved) {
    if (!path || strcmp(path, LINKER) != 0 || !argv || !argv[0] || !argv[1] || argv[1][0] != '/')
        return NULL;
    return realpath(argv[1], resolved) ? resolved : argv[1];
}

static int run(const char *path, char *const argv[], char *const envp[]) {
    execve_t real = real_execve ? real_execve : (execve_t)dlsym(RTLD_NEXT, "execve");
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
    int plain_spawn = strcmp(sym, "posix_spawn") == 0;
    spawn_t real = plain_spawn ? real_posix_spawn : real_posix_spawnp;
    if (!real) real = (spawn_t)dlsym(RTLD_NEXT, sym);
    if (!real) return ENOSYS;
    char buf[PATH_MAX];
    const char *found = strcmp(sym, "posix_spawnp") == 0 ? find_in_path(path, buf, sizeof buf) : path;
    if (needs_linker(found)) {
        char resolved[PATH_MAX];
        const char *self = realpath(found, resolved) ? resolved : found;
        char **a = linker_argv(self, argv);
        char **e = with_self(envp ? envp : environ, self);
        spawn_t plain = real_posix_spawn ? real_posix_spawn : (spawn_t)dlsym(RTLD_NEXT, "posix_spawn");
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
    readlink_t real = real_readlink ? real_readlink : (readlink_t)dlsym(RTLD_NEXT, "readlink");
    if (is_self_exe(path)) {
        ssize_t n = self_exe(buf, size);
        if (n >= 0) return n;
    }
    return real(path, buf, size);
}

ssize_t readlinkat(int dirfd, const char *path, char *buf, size_t size) {
    readlinkat_t real = real_readlinkat ? real_readlinkat : (readlinkat_t)dlsym(RTLD_NEXT, "readlinkat");
    if (is_self_exe(path)) {
        ssize_t n = self_exe(buf, size);
        if (n >= 0) return n;
    }
    return real(dirfd, path, buf, size);
}

char *realpath(const char *path, char *resolved) {
    realpath_t real = real_realpath ? real_realpath : (realpath_t)dlsym(RTLD_NEXT, "realpath");
    if (is_self_exe(path) && getenv(SELF) && *getenv(SELF)) {
        return real(getenv(SELF), resolved);
    }
    return real(path, resolved);
}

/* Locales. Android's C library has only "C" and "C.UTF-8": setlocale()
 * fails for other names, ignores LC_ALL, LANG and the rest for "" (the
 * environment's), and always answers "C" or "C.UTF-8". Wine takes
 * Windows' locale from that answer (a Japanese game's code page, 932) and
 * so ran every game in English, a Japanese one's text garbled. Here
 * setlocale() takes any name, and "" as the environment says: the C
 * library is set to UTF-8 (or "C"), and the name asked for is what
 * setlocale() answers from then on. LC_ALL's "" sets each category from
 * its own variable, as glibc's does: Wine takes Windows' code page from
 * LC_CTYPE and its language from LC_MESSAGES (a Japanese game's text in
 * Japan's code page, the game in English). */
#define CATEGORIES 16
static char locale_names[CATEGORIES][64];


/* The locale "" means for a category: LC_ALL, its own variable, LANG. */
static const char *locale_env(int category) {
    const char *v = getenv("LC_ALL");
    if (v && *v) return v;
    const char *name = NULL;
    switch (category) {
    case LC_CTYPE: name = "LC_CTYPE"; break;
    case LC_NUMERIC: name = "LC_NUMERIC"; break;
    case LC_TIME: name = "LC_TIME"; break;
    case LC_COLLATE: name = "LC_COLLATE"; break;
    case LC_MONETARY: name = "LC_MONETARY"; break;
    case LC_MESSAGES: name = "LC_MESSAGES"; break;
    }
    if (name && (v = getenv(name)) && *v) return v;
    v = getenv("LANG");
    return v && *v ? v : "C.UTF-8"; /* (Android's own for "") */
}

char *setlocale(int category, const char *locale) {
    setlocale_t real = real_setlocale ? real_setlocale : (setlocale_t)dlsym(RTLD_NEXT, "setlocale");
    if (!real) return NULL;
    if (category < 0 || category >= CATEGORIES) return real(category, locale);
    if (!locale) return locale_names[category][0] ? locale_names[category] : real(category, NULL);
    if (category == LC_ALL && !*locale) {
        static const int each[] = { LC_CTYPE, LC_NUMERIC, LC_TIME, LC_COLLATE, LC_MONETARY, LC_MESSAGES };
        for (size_t i = 0; i < sizeof each / sizeof *each; i++)
            if (!setlocale(each[i], locale_env(each[i]))) return NULL;
        /* (LC_ALL's answer: LC_CTYPE's.) */
        char *ctype = setlocale(LC_CTYPE, NULL);
        if (ctype && strlen(ctype) < sizeof locale_names[0]) strcpy(locale_names[LC_ALL], ctype);
        return ctype;
    }
    const char *want = *locale ? locale : locale_env(category);
    if (!strcmp(want, "C") || !strcmp(want, "POSIX") || !strncmp(want, "C.", 2)) {
        /* (One the C library has: its own answer from now on.) */
        char *set = real(category, want);
        if (set && category == LC_ALL) memset(locale_names, 0, sizeof locale_names);
        else if (set) locale_names[category][0] = 0;
        return set;
    }
    if (strlen(want) >= sizeof locale_names[0] || strchr(want, '/')) return NULL;
    int utf8 = strcasestr(want, "utf-8") || strcasestr(want, "utf8");
    if (!real(category, utf8 ? "C.UTF-8" : "C")) return NULL;
    if (category == LC_ALL) {
        for (int i = 0; i < CATEGORIES; i++) strcpy(locale_names[i], want);
    } else {
        strcpy(locale_names[category], want);
    }
    return locale_names[category];
}
