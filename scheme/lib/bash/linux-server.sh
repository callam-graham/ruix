# Appended to linux-6.12.121.sh for the server kernel's configuration
# (Phase 22): R2.12's configuration (LINUX_CONFIG) plus the options
# service containers need, brought up to date with olddefconfig. The
# kernel itself is then built by linux-6.12.121.sh unchanged.
#   CONFIG_MEMCG  the memory cgroup controller: containers' memory limits
# and, from Phase 24, the firewall (nftables-service-type) and WireGuard,
# built in (kernel modules come with Phase 25):
#   CONFIG_NF_TABLES ...  nf_tables with inet, netdev, conntrack, log,
#                 limit, NAT, masquerade, reject and fib expressions
#   CONFIG_WIREGUARD      the WireGuard tunnel

src_configure() {
    cp "${LINUX_CONFIG}/share/linux/config" .config
    chmod u+w .config
    cat >> .config <<'FRAGMENT'
CONFIG_MEMCG=y
CONFIG_NF_TABLES=y
CONFIG_NF_TABLES_INET=y
CONFIG_NF_TABLES_NETDEV=y
CONFIG_NFT_CT=y
CONFIG_NFT_LOG=y
CONFIG_NFT_LIMIT=y
CONFIG_NFT_MASQ=y
CONFIG_NFT_NAT=y
CONFIG_NFT_REJECT=y
CONFIG_NFT_FIB_IPV4=y
CONFIG_NFT_FIB_IPV6=y
CONFIG_NFT_FIB_INET=y
CONFIG_NF_LOG_SYSLOG=y
CONFIG_WIREGUARD=y
FRAGMENT
    linux_make olddefconfig
    for option in CONFIG_MEMCG CONFIG_CGROUP_PIDS CONFIG_CGROUP_SCHED CONFIG_USER_NS \
                  CONFIG_PID_NS CONFIG_NET_NS CONFIG_SECCOMP_FILTER \
                  CONFIG_NF_TABLES CONFIG_NF_TABLES_INET CONFIG_NF_TABLES_IPV4 CONFIG_NF_TABLES_IPV6 \
                  CONFIG_NF_TABLES_NETDEV CONFIG_NFT_CT CONFIG_NFT_LOG CONFIG_NFT_LIMIT CONFIG_NFT_MASQ \
                  CONFIG_NFT_NAT CONFIG_NFT_REJECT CONFIG_NFT_REJECT_INET CONFIG_NFT_FIB_INET \
                  CONFIG_NF_LOG_SYSLOG CONFIG_WIREGUARD; do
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
