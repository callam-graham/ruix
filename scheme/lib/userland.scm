;; The commands of installed systems (Phase 28), in place of BusyBox: the
;; uutils tools, brush, Nushell, Microsoft Edit and ntpd-rs, in Rust, and
;; dash as /bin/sh.
;; All are statically linked against musl: a system whose libraries are
;; damaged can still be repaired with them.
;;
;; Crates are pinned in the *-crates.scm files (`ruix import crates`), from
;; each release's Cargo.lock with the crates that have advisories moved to
;; fixed versions; the *-advisories.patch files make the same change to
;; the lock files the builds use.
(import "build-system.scm")
(import "coreutils-crates.scm")
(import "findutils-crates.scm")
(import "diffutils-crates.scm")
(import "grep-crates.scm")
(import "sed-crates.scm")
(import "brush-crates.scm")
(import "edit-crates.scm")
(import "ntpd-rs-crates.scm")
(import "procs-crates.scm")
(import "ruix-base.scm")
(import "userland-c.scm")
(import "ca-certificates.scm")
(import "system-x86_64.scm")
(import "nushell-crates.scm")

(include-text coreutils-advisories-patch "bash/coreutils-0.13.0-advisories.patch")
(include-text findutils-advisories-patch "bash/findutils-0.11.0-advisories.patch")
(include-text diffutils-advisories-patch "bash/diffutils-0.6.0-advisories.patch")
(include-text grep-advisories-patch "bash/grep-0.2.0-advisories.patch")
(include-text sed-advisories-patch "bash/sed-0.3.0-advisories.patch")
(include-text sed-musl-tests-patch "bash/sed-0.3.0-musl-tests.patch")
(include-text brush-advisories-patch "bash/brush-0.5.0-advisories.patch")
(include-text edit-advisories-patch "bash/edit-2.0.0-advisories.patch")
(include-text procs-advisories-patch "bash/procs-0.14.12-advisories.patch")
(include-text ntpd-rs-advisories-patch "bash/ntpd-rs-1.9.0-advisories.patch")

(define (github-tag repository tag)
  (list (string-append "https://github.com/" repository "/archive/refs/tags/" tag ".tar.gz")))

(define (skip-tests names)
  (if (null? names) (list) (cons "--skip" (cons (car names) (skip-tests (cdr names))))))

;; Tests of coreutils that need what a build does not have:
(define coreutils-skipped-tests
  (list
   ;; other accounts and groups, and not to run as root.
   "test_chgrp::basic_succeeds"
   "test_chgrp::test_from_option"
   "test_chgrp::test_from_with_reference"
   "test_chgrp::test_numeric_group_formats"
   "test_chgrp::test_preserve_root"
   "test_chgrp::test_preserve_root_symlink"
   "test_chgrp::test_preserve_root_symlink_cwd_root"
   "test_chgrp::test_subdir_permission_denied"
   "test_chgrp::test_traverse_symlinks"
   "test_chown::test_chown_only_owner"
   "test_chown::test_chown_only_owner_colon"
   "test_chown::test_chown_only_user_id"
   "test_chown::test_chown_owner_group"
   "test_chown::test_chown_owner_group_id"
   "test_chown::test_chown_owner_group_mix"
   "test_cp::test_cp_r_symlink"
   "test_date::test_date_set_valid"
   "test_date::test_date_set_valid_2"
   "test_date::test_date_set_valid_3"
   "test_date::test_date_set_valid_4"
   "test_id::test_id_groups_ordering"
   "test_id::test_id_name"
   "test_id::test_id_no_specified_user"
   "test_logname::test_normal"
   "test_logname::test_output_format"
   "test_mv::test_mv_cross_device_preserves_ownership"
   "test_mv::test_mv_cross_device_preserves_ownership_recursive"
   "test_tee::linux_only::test_permission_denied_clean"
   "test_test::test_file_not_owned_by_egid"
   "test_test::test_file_not_owned_by_euid"
   "test_touch::test_touch_system_fails"
   ;; French messages, which are not built in.
   "test_error_messages_french_translation"
   "test_french_colored_error_messages"
   "test_help_messages_french_translation"
   "test_sort::test_french_translations"
   "test_chmod::test_chmod_colored_output"
   "test_date::test_date_rejects_nonexistent_dst_inputs"
   "test_df::test_column_width_if_header_contains_unicode_chars"
   "test_env::test_env_french"
   "test_ls::test_localized_possible_values"
   "test_sort::test_argument_suggestion"
   "test_sort::test_clap_localization_help_message"
   "test_sort::test_clap_localization_invalid_value"
   "test_sort::test_clap_localization_unknown_argument"
   "test_sort::test_error_colors_disabled"
   "test_sort::test_error_colors_enabled"
   "test_sort::test_help_colors_disabled"
   "test_sort::test_help_colors_enabled"
   ;; time zone data.
   "test_date::test_date_iso_numeric_timezone"
   "test_date::test_date_locale_default_format_timezone_position"
   "test_date::test_date_tz"
   "test_date::test_date_tz_various_formats"
   "test_date::test_date_tz_with_relative_time"
   "test_date::test_date_utc_time"
   "test_date::test_date_utc_vs_local"
   ;; devices, programs and files the sandbox does not have (its sh is bash 2.05b, which loses traps under sh -c).
   "test_chmod::test_chmod_readonly_filesystem"
   "test_cp::test_cp_one_file_system"
   "test_cp::test_cp_reflink_always_failure"
   "test_cp::test_cp_reflink_never"
   "test_env::test_attached_option_value_does_not_consume_command"
   "test_env::test_env0_from_with_command"
   "test_env::test_flags_after_command"
   "test_env::test_option_value_starting_with_split_string_is_not_split"
   "test_hostname::test_hostname_ip"
   "test_install::test_install_dev_full_as_dst"
   "test_ls::test_device_number"
   "test_ls::test_ls_capabilities"
   "test_sort::test_spill_write_error_does_not_panic"
   "test_tail::test_stdin_via_script_redirection_and_pipe"
   "test_timeout::test_forward_sigint_to_child::duration_1___0__"
   "test_timeout::test_forward_sigint_to_child::duration_2___10__"
   "test_timeout::test_kill_subprocess"
   "test_timeout::test_terminate_child_on_receiving_terminate::duration_1___0__"
   "test_timeout::test_terminate_child_on_receiving_terminate::duration_2___10__"
   "test_timeout::test_zero_kill_after_does_not_escalate_on_sigint::duration_1___0__"
   "test_timeout::test_zero_kill_after_does_not_escalate_on_sigint::duration_2___10__"
   "test_who::test_boot"
   ;; quiet machines: tail may see the file between its truncation and writing.
   "test_tail::test_follow_when_files_are_pointing_to_same_relative_file_and_file_stays_same_size"
   ;; a current GNU stat to compare with (this one is from 2003).
   "test_stat::test_format_created_seconds"
   "test_stat::test_format_created_time"
   "test_stat::test_fs_format"
   "test_stat::test_multi_files"
   "test_stat::test_percent_escaping"
   "test_stat::test_symlinks"
   "test_stat::test_terse_normal_format"))

;; Every command of coreutils but stdbuf (it preloads a shared library,
;; which a static build cannot make) and SELinux's two. One program with a
;; link for each command.
(define coreutils
  (cargo-package "uutils-coreutils-0.13.0" "uutils-coreutils-0.13.0.tar.gz"
                 "5830c023555ea8e98505e8cfb09524d3097f427c5e58ef197a943e6cb73af9b0"
                 (github-tag "uutils/coreutils" "0.13.0")
                 coreutils-crates
                 (apply cargo-test-flags
                        (append (list "--lib" "--bins" "--tests" "--no-fail-fast" "--" "--exact")
                                (skip-tests coreutils-skipped-tests)))
                 (source-directory "coreutils-0.13.0")
                 (patches coreutils-advisories-patch)
                 (cargo-flags "--features" "feat_os_unix_musl")
                 (post-install-commands "
for command in $(\"${PREFIX}/bin/coreutils\" --list); do
    [ \"${command}\" = coreutils ] || ln -s coreutils \"${PREFIX}/bin/${command}\"
done
")))

(define findutils
  (cargo-package "uutils-findutils-0.11.0" "uutils-findutils-0.11.0.tar.gz"
                 "43d1fbb69a0e67e708435bd104966d1dd61357755452b733db9dabfd66cbf974"
                 (github-tag "uutils/findutils" "0.11.0")
                 findutils-crates
                 ;; Skipped: a test that root may not write /etc/shadow, one of
                 ;; creation times (Rust has none on musl, so find has no
                 ;; -newerB), one of the source files' times, which builds set,
                 ;; one that runs /bin/true, and one that wants more than the
                 ;; 128 KiB of arguments musl reports as xargs's limit.
                 (cargo-test-flags "--lib" "--bins" "--tests" "--"
                                   "--skip" "get_or_create_file_test"
                                   "--skip" "newer_time_matcher"
                                   "--skip" "test_find_newer_xy_before_changed_time"
                                   "--skip" "exec_accepts_relative_path_entries"
                                   "--skip" "xargs_explicit_size_can_exceed_default_cap")
                 (source-directory "findutils-0.11.0")
                 (patches findutils-advisories-patch)
                 (post-install-commands "rm \"${PREFIX}/bin/testing-commandline\"")))

(define diffutils
  (cargo-package "uutils-diffutils-0.6.0" "uutils-diffutils-0.6.0.tar.gz"
                 "74f9c60ae86a63433bc82190e473b943057153d63f6ad39e646cc84350a3d9fa"
                 (github-tag "uutils/diffutils" "v0.6.0")
                 diffutils-crates
                 ;; Those skipped need an ed.
                 (cargo-test-flags "--lib" "--bins" "--tests" "--"
                                   "--skip" "ed_diff::tests::test_permutations")
                 (source-directory "diffutils-0.6.0")
                 (patches diffutils-advisories-patch)
                 (post-install-commands "
ln -s diffutils \"${PREFIX}/bin/diff\"
ln -s diffutils \"${PREFIX}/bin/cmp\"
")))

(define grep
  (cargo-package "uutils-grep-0.2.0" "uutils-grep-0.2.0.tar.gz"
                 "aabb48c5f14aa46befa4b0b2848889d3ca2ff819d5855acfab590f7f47d223b9"
                 (github-tag "uutils/grep" "0.2.0")
                 grep-crates
                 (cargo-test-flags "--lib" "--bins" "--tests")
                 (source-directory "grep-0.2.0")
                 (patches grep-advisories-patch)))

(define sed
  (cargo-package "uutils-sed-0.3.0" "uutils-sed-0.3.0.tar.gz"
                 "d879d292ff93f4f769f299fb183be69d3ea6bcedeb2a698d944595ebc3a8dd6c"
                 (github-tag "uutils/sed" "0.3.0")
                 sed-crates
                 (cargo-test-flags "--lib" "--bins" "--tests")
                 (source-directory "sed-0.3.0")
                 (patches sed-advisories-patch sed-musl-tests-patch)))

;; /bin/sh until brush passes bootstrap/test-posix-shell.sh (C; docs/non-rust-packages.md).
;; dash has no test suite.
(define dash
  (gnu-package "dash-0.5.13.6" "dash-0.5.13.6.tar.gz"
               "26aac476f476cef391c600cb064417d82a5465d8fc7c4fd56158c276e86538c1"
               (list "https://ftp.osuosl.org/pub/blfs/conglomeration/dash/dash-0.5.13.6.tar.gz"
                     "http://gondor.apana.org.au/~herbert/dash/files/dash-0.5.13.6.tar.gz")
               (static-musl)
               (without-tests "dash's release has no test suite")
               (post-install-commands "ln -s dash \"${PREFIX}/bin/sh\"")))

;; A POSIX and bash shell in Rust, on trial as /bin/sh.
(define brush
  (cargo-package "brush-0.5.0" "brush-0.5.0.tar.gz"
                 "c55a57d399112d5509b17518e756acb613886702bccfe9243ba2020a664fc066"
                 (github-tag "reubeno/brush" "brush-shell-v0.5.0")
                 brush-crates
                 ;; Not its comparison with bash, which wants a complete
                 ;; system around it (some cases never end without one).
                 (cargo-test-flags "--lib" "--bins" "--test" "brush-version-tests"
                                   "--test" "brush-completion-tests"
                                   "--test" "brush-integration-tests")
                 (source-directory "brush-brush-shell-v0.5.0")
                 (patches brush-advisories-patch)
                 (cargo-install-paths "brush-shell")))

;; Its Find and Replace need the ICU library (C++), which it loads while
;; running and a static program cannot: they say so instead of searching.
(define edit
  (cargo-package "edit-2.0.0" "edit-2.0.0.tar.gz"
                 "f35da309c5f3d92b10e5c4b2267e4d5e29d809b2aa460e80326b11f7feba72a5"
                 (github-tag "microsoft/edit" "v2.0.0")
                 edit-crates
                 (cargo-test-flags "--lib" "--bins" "--tests" "--"
                                   ;; Replacing needs ICU.
                                   "--skip" "replace_one_zero_width"
                                   "--skip" "replace_all_zero_width")
                 (patches edit-advisories-patch)
                 (cargo-install-paths "crates/edit")))

;; Processes (`procs`, `procs --watch`), in place of ps and top: uutils
;; procps has no usable release yet. Without its view of Docker's
;; containers. rkyv's advisory (security/procs-advisories.txt) is in an
;; optional crate that is not compiled.
(define procs
  (cargo-package "procs-0.14.12" "procs-0.14.12.tar.gz"
                 "f2fab583fe98a9ae9505c5eecf4f3d9d4ad9bcb5d478a8222d52c87aa1ac602e"
                 (github-tag "dalance/procs" "v0.14.12")
                 procs-crates
                 (patches procs-advisories-patch)
                 (cargo-flags "--no-default-features")
                 (cargo-test-flags "--bins")))

;; A login shell for those who choose it (docs/manual/src/shells.md), never
;; /bin/sh. Without its features for web requests, databases, editors'
;; protocols and AI agents, which bring C code (SQLite, a TLS library). The
;; advisory left (quick-xml, slow on hostile XML) is in the reader of the
;; Wayland protocol files, used only while building
;; (security/nushell-advisories.txt).
(define nushell
  (cargo-package "nushell-0.118.0" "nushell-0.118.0.tar.gz"
                 "0f9513a044e75503b6b34302f12812886d95d260febd4e0c2bbff0060bfb544b"
                 (github-tag "nushell/nushell" "0.118.0")
                 nushell-crates
                 (cargo-packages "nu" "nu-parser" "nu-protocol" "nu-engine")
                 (cargo-flags "--no-default-features" "--features" "nu/plugin,nu/trash-support")
                 (cargo-test-flags "--lib" "--bins")
                 (post-install-commands "test -x \"${PREFIX}/bin/nu\"")))

;; The clock, by NTP with NTS (authenticated, its keys agreed with
;; post-quantum TLS). Without following SRV records, which is experimental
;; and needs a second DNS resolver.
(define ntpd-rs-package "ntpd-rs-1.9.0")
(define ntpd-rs
  (cargo-package ntpd-rs-package "ntpd-rs-1.9.0.tar.gz"
                 "93e81ee89ede4367aff13d9cf99d640b9dfe2c7be65c3a6f2ae2a57052804a52"
                 (github-tag "pendulum-project/ntpd-rs" "v1.9.0")
                 ntpd-rs-crates
                 (source-directory "statime-1.9.0")
                 (patches ntpd-rs-advisories-patch)
                 (cargo-packages "ntpd" "ntp-proto")
                 (cargo-flags "--no-default-features" "--features" "ntpd/aws-lc,ntpd/rustcrypto")
                 (cargo-test-flags "--lib" "--bins" "--"
                                   ;; It asks a DNS server.
                                   "--skip" "allow_srv_direct_name_resolution")
                 (cargo-install-paths "ntpd")))

;; The system profile of installed systems (Phase 28): OpenSSH and musl's
;; loader (which it needs), dash as sh, and the commands people and scripts
;; use. A profile with more is made from its links and packages, as
;; desktop-profile (session.scm) is; one with BusyBox for rescues:
;;   (system-profile "rescue-profile"
;;                   (cons (list "bin/busybox" "busybox" "bin/busybox") base-profile-links)
;;                   base-profile-packages)
(define (%links directory label names)
  (map (lambda (n) (list (string-append directory "/" n) label (string-append directory "/" n))) names))
(define base-profile-links
  (append
   (list (list "bin/sh" "dash" "bin/dash")
         (list "lib/ld-musl-x86_64.so.1" "musl" "lib/libc.so")
         ;; /lib is the profile's lib: the kernel's modules, linked at
         ;; activation by kernel-modules-service-type.
         (list "lib/modules" "" "/run/ruix/modules")
         (list "bin/ip" "iproute2" "sbin/ip")
         (list "bin/bridge" "iproute2" "sbin/bridge"))
   (%links "bin" "ssh" (list "ssh" "ssh-keygen"))
   (%links "sbin" "ssh" (list "sshd"))
   (%links "libexec" "ssh" (list "sshd-session" "sshd-auth"))
   (%links "bin" "uutils"
           (list "[" "base32" "base64" "basename" "cat" "chgrp" "chmod" "chown" "chroot" "cksum" "comm"
                 "cp" "csplit" "cut" "date" "dd" "df" "dirname" "du" "echo" "env" "expand" "expr"
                 "factor" "false" "fmt" "fold" "groups" "head" "hostname" "id" "install" "join" "kill"
                 "link" "ln" "logname" "ls" "md5sum" "mkdir" "mkfifo" "mknod" "mktemp" "more" "mv" "nice"
                 "nl" "nohup" "nproc" "numfmt" "od" "paste" "printenv" "printf" "pwd" "readlink"
                 "realpath" "rm" "rmdir" "seq" "sha256sum" "sha512sum" "shred" "shuf" "sleep" "sort"
                 "split" "stat" "stty" "sum" "sync" "tac" "tail" "tee" "test" "timeout" "touch" "tr"
                 "true" "truncate" "tty" "uname" "unexpand" "uniq" "unlink" "uptime" "wc" "who"
                 "whoami" "yes"))
   (%links "bin" "findutils" (list "find" "xargs"))
   (%links "bin" "diffutils" (list "diff" "cmp"))
   (%links "bin" "grep" (list "grep"))
   (%links "bin" "sed" (list "sed"))
   (%links "bin" "edit" (list "edit"))
   (%links "bin" "procs" (list "procs"))
   (%links "bin" "gawk" (list "gawk" "awk"))
   (%links "bin" "tar" (list "tar"))
   (%links "bin" "gzip" (list "gzip" "gunzip" "zcat"))
   (%links "bin" "util-linux" (list "blkid" "blockdev" "dmesg" "fdisk" "findmnt" "flock" "fstrim" "hwclock" "logger" "losetup"
                 "lsblk" "lscpu" "lsns" "mkswap" "mount" "nsenter" "setsid" "sfdisk" "swapoff" "swapon"
                 "umount" "unshare" "wipefs"))
   (%links "bin" "ruix-base" (list "ruix-net"))
   (%links "bin" "ntpd-rs" (list "ntp-ctl"))))
(define base-profile-packages
  (list (list "dash" "dash-0.5.13.6") (list "uutils" "uutils-coreutils-0.13.0")
        (list "findutils" "uutils-findutils-0.11.0") (list "diffutils" "uutils-diffutils-0.6.0")
        (list "grep" "uutils-grep-0.2.0") (list "sed" "uutils-sed-0.3.0")
        (list "edit" "edit-2.0.0") (list "procs" "procs-0.14.12")
        (list "gawk" "gawk-5.4.2") (list "tar" "tar-1.35") (list "gzip" gzip-package)
        (list "util-linux" util-linux-package) (list "iproute2" iproute2-package)
        (list "ruix-base" ruix-base-package) (list "ntpd-rs" ntpd-rs-package)))
(define base-profile (system-profile "base-profile" base-profile-links base-profile-packages))

(define userland
  (declarations base-profile ca-certificates coreutils findutils diffutils grep sed dash brush edit procs nushell ntpd-rs
                ruix-base userland-c
                (security-identity ntpd-rs-package "cpe:2.3:a:tweedegolf:ntpd-rs:1.9.0")))
