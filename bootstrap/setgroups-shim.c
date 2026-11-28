/*
 * Demo-only trust exception: no-op setgroups() and initgroups() for LD_PRELOAD.
 *
 * OpenSSH's privilege separation calls setgroups(), which fails with EPERM
 * inside an unprivileged user namespace (bwrap demonstrations) and when the
 * QEMU demo runs sshd's privsep user mapped to uid 0. This shim makes the call
 * succeed without changing supplementary groups. It must never be used on a
 * real system: it silently weakens privilege separation. It is built by
 * bootstrap/build-setgroups-shim.sh and imported as the `setgroups-shim` seed
 * so `ruix seeds --inventory` shows it.
 */
#include <grp.h>
#include <stddef.h>

int setgroups(size_t size, const gid_t *list) {
  (void)size;
  (void)list;
  return 0;
}

/* musl's initgroups() calls setgroups() internally, which a preload cannot
 * interpose, so initgroups() is replaced as well. */
int initgroups(const char *user, gid_t group) {
  (void)user;
  (void)group;
  return 0;
}
