;; Network services for routers (Phase 25): dnsmasq (DHCP, router
;; advertisements and names for the LAN's machines) and Unbound (a
;; validating, recursive DNS resolver), against glibc. Service types:
;; scheme/lib/services/router.scm.
;;
;; - dnsmasq has a Makefile only. Its default build: DHCP and DHCPv6,
;;   router advertisements, TFTP, lease scripts; no D-Bus, IDN or DNSSEC
;;   (Unbound validates). It has no test suite.
;; - Unbound with OpenSSL and expat (unbound-anchor reads the root trust
;;   anchor's XML). Its unit tests run in the build (`make test`).
;;
;; Signatures checked on 2026-12-18: dnsmasq by Simon Kelley's key
;; (D6EACBD6EE46B834248D111215CDDA6AE19135A2); Unbound by NLnet Labs'
;; releases key G2 (231018690C4D903EF419146AA144323DEAACDF45, as
;; nlnetlabs.nl/downloads/keys/releases-g2.asc), and its archive matched
;; the published SHA-256; expat by Sebastian Pipping's key
;; (3176EF7DB2367F1FCA4F306B1F9B0E909AF37285).
(import "build-system.scm")
(import "libraries.scm")
(import "ca-certificates.scm")

(define dnsmasq-package "dnsmasq-2.93")
(define expat-package "expat-2.11.0")
(define unbound-package "unbound-1.26.3")

(define network-services
  (declarations
   libraries
   ca-certificates
   (security-identity dnsmasq-package "cpe:2.3:a:thekelleys:dnsmasq:2.93")
   (security-identity expat-package "cpe:2.3:a:libexpat_project:libexpat:2.11.0")
   (security-identity unbound-package "cpe:2.3:a:nlnetlabs:unbound:1.26.3")
   (gnu-package dnsmasq-package "dnsmasq-2.93.tar.xz"
                "0c00d4e5c97c8306e5fb932b348b34269c9c29a0e7df0e8e82958b407092bc19"
                (list "https://thekelleys.org.uk/dnsmasq/dnsmasq-2.93.tar.xz")
                (configure-command ":")
                (make-flags "PREFIX=@output:out" "CC=x86_64-unknown-linux-gnu-gcc")
                (without-tests "it has none"))
   (gnu-package expat-package "expat-2.11.0.tar.xz"
                "61e7614b602201c28a189dafee78f5bceaee192bbde46a930752ff09cf5542fa"
                (list "https://github.com/libexpat/libexpat/releases/download/R_2_11_0/expat-2.11.0.tar.xz")
                (configure-flags "--disable-static" "--without-docbook" "--without-examples")
                ;; Its tests run through run.sh, a Bash script found by
                ;; /usr/bin/env, which the build sandbox does not have.
                (prepare-commands "sed -i \"1s|.*|#!$(command -v bash)|\" run.sh.in"))
   (gnu-package unbound-package "unbound-1.26.3.tar.gz"
                "9a5d920d9bfbfda561a9e14fad286f3d76906d037c5a152c75c895539da5df04"
                (list "https://nlnetlabs.nl/downloads/unbound/unbound-1.26.3.tar.gz")
                (build-inputs "openssl-3.5.10-gnu" expat-package)
                (configure-flags "--disable-static"
                                 "--with-ssl=@input:openssl-3.5.10-gnu"
                                 "--with-libexpat=@input:expat-2.11.0"
                                 "--with-conf-file=/etc/unbound/unbound.conf"
                                 "--with-rootkey-file=/var/lib/unbound/root.key"
                                 "--with-pidfile=/run/unbound/unbound.pid"
                                 "--with-username=unbound")
                (test-target "test"))))
