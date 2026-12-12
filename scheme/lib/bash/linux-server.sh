# Appended to linux-6.12.121.sh for the server kernel's configuration
# (Phase 22): R2.12's configuration (LINUX_CONFIG) plus the options
# service containers need, brought up to date with olddefconfig. The
# kernel itself is then built by linux-6.12.121.sh unchanged.
#   CONFIG_MEMCG  the memory cgroup controller: containers' memory limits

src_configure() {
    cp "${LINUX_CONFIG}/share/linux/config" .config
    chmod u+w .config
    cat >> .config <<'FRAGMENT'
CONFIG_MEMCG=y
FRAGMENT
    linux_make olddefconfig
    for option in CONFIG_MEMCG CONFIG_CGROUP_PIDS CONFIG_CGROUP_SCHED CONFIG_USER_NS \
                  CONFIG_PID_NS CONFIG_NET_NS CONFIG_SECCOMP_FILTER; do
        grep -qx "${option}=y" .config || { echo "${option} is not set" >&2; exit 1; }
    done
}

src_compile() {
    :
}

src_install() {
    mkdir -p "${PREFIX}/share/linux"
    cp .config "${PREFIX}/share/linux/config"
}
