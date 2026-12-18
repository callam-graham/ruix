;; Network services for routers (Phase 25, scheme/lib/network-services.scm):
;; dnsmasq and Unbound.
;;   ruix build scheme/chains/network-services.scm --store DIR
(import "../lib/network-services.scm")
(module network-services
        (root "dnsmasq-2.93" "out")
        (root "unbound-1.26.3" "out"))
