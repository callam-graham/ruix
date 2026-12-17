;; The server kernel (Phase 22): Linux 6.12.121 as R2.12 builds it
;; (linux-x86_64.scm), with the options service containers need added to
;; its configuration (bash/linux-server.sh): memory cgroups, so containers'
;; memory limits work, and (Phase 24) nf_tables and WireGuard, built in,
;; for the firewall and tunnels. R2.12's own kernel, whose outputs are recorded, is
;; unchanged. Phase 25 revisits the kernel for real hardware.
(import "linux-x86_64.scm")

(include-text linux-server-sh "bash/linux-server.sh")

(define (%linux-server-step name script config)
  (system-step name script (list "linux-6.12.121.tar.xz") "" ""
               (list)
               (append (list config system-musl "elfutils-0.191" "openssl-3.5.10" "zlib-1.4")
                       linux-tools)
               (list (environment "LINUX_STAGE" "kernel")
                     (environment "MUSL" (string-append "@input:" system-musl))
                     (environment "ELF" "@input:elfutils-0.191")
                     (environment "OPENSSL" "@input:openssl-3.5.10")
                     (environment "ZLIB" "@input:zlib-1.4")
                     (environment "LINUX_CONFIG" (string-append "@input:" config)))
               (list)))

(define linux-server
  (declarations
   linux-x86_64
   (security-identity "linux-6.12.121-server" "cpe:2.3:o:linux:linux_kernel:6.12.121")
   (%linux-server-step "linux-config-6.12.121-server"
                       (string-append linux-6.12.121-sh linux-server-sh)
                       "linux-config-6.12.121")
   (%linux-server-step "linux-6.12.121-server" linux-6.12.121-sh
                       "linux-config-6.12.121-server")))
