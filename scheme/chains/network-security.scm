;; The network security packages (Phase 24, scheme/lib/network-security.scm):
;; nftables, WireGuard's tools and Rosenpass.
;;   ruix build scheme/chains/network-security.scm --store DIR
(import "../lib/network-security.scm")
(module network-security
        (root "nftables-1.1.7" "out")
        (root "wireguard-tools-1.0.20260223" "out")
        (root "rosenpass-0.2.3" "out"))
