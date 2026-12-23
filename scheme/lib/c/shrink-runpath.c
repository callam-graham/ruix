/* shrink-runpath [--replace OLD NEW] FILE...: in each 64-bit little-endian ELF file, drop the
 * RUNPATH (or RPATH) directories that hold none of the file's needed
 * libraries, as Nix's patchelf --shrink-rpath does, so an output refers
 * only to the store objects it loads from. $ORIGIN entries are kept.
 * The string is rewritten in place (it only gets shorter; the rest is
 * zeroed). With --replace, a kept directory OLD becomes NEW, which must
 * not be longer (GCC's own library directory becomes gcc-libs', Phase 28).
 * Other files are left alone. For ruix's gnu-package (Phase 20).
 */
#include <elf.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static unsigned char *data;
static size_t size;
static const char *replace_old, *replace_new;

static int read_file(const char *path) {
    int fd = open(path, O_RDONLY);
    struct stat st;
    if (fd < 0 || fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)) {
        if (fd >= 0) close(fd);
        return -1;
    }
    size = st.st_size;
    data = malloc(size ? size : 1);
    size_t got = 0;
    while (got < size) {
        ssize_t n = read(fd, data + got, size - got);
        if (n <= 0) { close(fd); return -1; }
        got += n;
    }
    close(fd);
    return 0;
}

/* The file offset of virtual address `addr`, or 0. */
static size_t offset_of(Elf64_Ehdr *eh, Elf64_Addr addr) {
    Elf64_Phdr *ph = (Elf64_Phdr *)(data + eh->e_phoff);
    for (int i = 0; i < eh->e_phnum; i++)
        if (ph[i].p_type == PT_LOAD && addr >= ph[i].p_vaddr && addr < ph[i].p_vaddr + ph[i].p_filesz)
            return addr - ph[i].p_vaddr + ph[i].p_offset;
    return 0;
}

static int shrink(const char *path) {
    if (read_file(path) != 0) return 0;
    Elf64_Ehdr *eh = (Elf64_Ehdr *)data;
    if (size < sizeof *eh || memcmp(eh->e_ident, ELFMAG, SELFMAG) != 0
        || eh->e_ident[EI_CLASS] != ELFCLASS64 || eh->e_ident[EI_DATA] != ELFDATA2LSB
        || eh->e_phoff + (size_t)eh->e_phnum * sizeof(Elf64_Phdr) > size)
        goto done;
    Elf64_Phdr *ph = (Elf64_Phdr *)(data + eh->e_phoff);
    Elf64_Dyn *dyn = NULL;
    size_t ndyn = 0;
    for (int i = 0; i < eh->e_phnum; i++)
        if (ph[i].p_type == PT_DYNAMIC && ph[i].p_offset + ph[i].p_filesz <= size) {
            dyn = (Elf64_Dyn *)(data + ph[i].p_offset);
            ndyn = ph[i].p_filesz / sizeof *dyn;
        }
    if (!dyn) goto done;
    Elf64_Addr strtab = 0;
    long runpath = -1;
    for (size_t i = 0; i < ndyn && dyn[i].d_tag != DT_NULL; i++) {
        if (dyn[i].d_tag == DT_STRTAB) strtab = dyn[i].d_un.d_ptr;
        if (dyn[i].d_tag == DT_RUNPATH || dyn[i].d_tag == DT_RPATH) runpath = dyn[i].d_un.d_val;
    }
    if (!strtab || runpath < 0) goto done;
    size_t strings = offset_of(eh, strtab);
    if (!strings || strings + runpath >= size) goto done;
    char *old = (char *)data + strings + runpath;
    size_t len = strnlen(old, size - strings - runpath);
    char *copy = strndup(old, len), *kept = calloc(len + 1, 1);
    for (char *dir = strtok(copy, ":"); dir; dir = strtok(NULL, ":")) {
        int keep = strncmp(dir, "$ORIGIN", 7) == 0;
        for (size_t i = 0; !keep && i < ndyn && dyn[i].d_tag != DT_NULL; i++) {
            if (dyn[i].d_tag != DT_NEEDED) continue;
            char lib[4096];
            snprintf(lib, sizeof lib, "%s/%s", dir, (char *)data + strings + dyn[i].d_un.d_val);
            keep = access(lib, F_OK) == 0;
        }
        if (keep) {
            if (*kept) strcat(kept, ":");
            strcat(kept, replace_old && strcmp(dir, replace_old) == 0 ? replace_new : dir);
        }
    }
    if (strlen(kept) < len) {
        int fd = open(path, O_WRONLY);
        char *replacement = calloc(len, 1);
        memcpy(replacement, kept, strlen(kept));
        if (fd < 0 || pwrite(fd, replacement, len, strings + runpath) != (ssize_t)len) {
            perror(path);
            return 1;
        }
        close(fd);
        printf("shrink-runpath: %s: %s -> %s\n", path, old, kept);
        free(replacement);
    }
    free(copy);
    free(kept);
done:
    free(data);
    return 0;
}

int main(int argc, char **argv) {
    int failed = 0, first = 1;
    if (argc > 3 && strcmp(argv[1], "--replace") == 0) {
        replace_old = argv[2];
        replace_new = argv[3];
        first = 4;
        if (strlen(replace_new) >= strlen(replace_old)) {
            fprintf(stderr, "shrink-runpath: %s is not shorter than %s\n", replace_new, replace_old);
            return 1;
        }
    }
    for (int i = first; i < argc; i++) failed |= shrink(argv[i]);
    return failed;
}
