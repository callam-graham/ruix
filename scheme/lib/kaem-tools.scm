;; Phase 7 R2, step 4: the first userland, built by kaem and tcc-0.9.27
;; against the Mes C library, as in live-bootstrap: make, patch, gzip, tar,
;; sed, bzip2, coreutils, yacc and bash. Nothing here has a shell until
;; bash itself: make runs recipe lines directly, and live-bootstrap's
;; makefiles (mk/ in each step) avoid shell syntax.
;;
;; Each step's script is live-bootstrap's pass1.kaem, adapted mechanically
;; (scheme/lib/kaem/<step>.kaem). Each package is its own store output;
;; later steps put the earlier ones on PATH.
(import "platform.scm")
(import "live-bootstrap.scm")
(import "tcc.scm")

(define (gnu-mirror path)
  (list (string-append "https://mirrors.kernel.org/gnu/" path)
        (string-append "https://ftpmirror.gnu.org/gnu/" path)
        (string-append "https://ftp.gnu.org/gnu/" path)))

(include-text make-3.82-kaem "kaem/make-3.82.kaem")
(include-text patch-2.5.9-kaem "kaem/patch-2.5.9.kaem")
(include-text gzip-1.2.4-kaem "kaem/gzip-1.2.4.kaem")
(include-text tar-1.12-kaem "kaem/tar-1.12.kaem")
(include-text sed-4.0.9-kaem "kaem/sed-4.0.9.kaem")
(include-text bzip2-1.0.8-kaem "kaem/bzip2-1.0.8.kaem")
(include-text coreutils-5.0-kaem "kaem/coreutils-5.0.kaem")
(include-text oyacc-6.6-kaem "kaem/oyacc-6.6.kaem")
(include-text bash-2.05b-kaem "kaem/bash-2.05b.kaem")

;; Tools on PATH, newest first, as each step completes.
;; tcc-0.9.27 has the Mes headers (mes-x86 include/mes) built in, and
;; sandboxes mount only declared inputs, so mes-x86 is declared with it.
(define kaem-tools-0 (list "tcc-0.9.27" "mes-x86"))
(define kaem-tools-1 (cons "make-3.82" kaem-tools-0))
(define kaem-tools-2 (cons "patch-2.5.9" kaem-tools-1))
(define kaem-tools-3 (cons "gzip-1.2.4" kaem-tools-2))
(define kaem-tools-4 (cons "tar-1.12" kaem-tools-3))
(define kaem-tools-5 (cons "sed-4.0.9" kaem-tools-4))
(define kaem-tools-6 (cons "bzip2-1.0.8" kaem-tools-5))
(define kaem-tools-7 (cons "coreutils-5.0" kaem-tools-6))
(define kaem-tools-8 (cons "oyacc-6.6" kaem-tools-7))

(define kaem-tools
  (declarations
   live-bootstrap-source
   tcc-0.9.27
   (source "make-3.82.tar.bz2" "e2c1a73f179c40c71e2fe8abf8a8a0688b8499538512984da4a76958d0402966"
           (gnu-mirror "make/make-3.82.tar.bz2") "source")
   (source "patch-2.5.9.tar.gz" "ecb5c6469d732bcf01d6ec1afe9e64f1668caba5bfdb103c28d7f537ba3cdb8a"
           (gnu-mirror "patch/patch-2.5.9.tar.gz") "source")
   (source "gzip-1.2.4.tar.gz" "1ca41818a23c9c59ef1d5e1d00c0d5eaa2285d931c0fb059637d7c0cc02ad967"
           (gnu-mirror "gzip/gzip-1.2.4.tar.gz") "source")
   (source "tar-1.12.tar.gz" "c6c37e888b136ccefab903c51149f4b7bd659d69d4aea21245f61053a57aa60a"
           (gnu-mirror "tar/tar-1.12.tar.gz") "source")
   (source "sed-4.0.9.tar.gz" "c365874794187f8444e5d22998cd5888ffa47f36def4b77517a808dec27c0600"
           (gnu-mirror "sed/sed-4.0.9.tar.gz") "source")
   (source "bzip2-1.0.8.tar.gz" "ab5a03176ee106d3f0fa90e381da478ddae405918153cca248e682cd0c4a2269"
           (list "https://sourceware.org/pub/bzip2/bzip2-1.0.8.tar.gz") "source")
   (source "coreutils-5.0.tar.bz2" "c25b36b8af6e0ad2a875daf4d6196bd0df28a62be7dd252e5f99a4d5d7288d95"
           (gnu-mirror "coreutils/coreutils-5.0.tar.bz2") "source")
   (source "oyacc-6.6.tar.gz" "eb0866e740b79bd3a23e0ca47885eb3148aab18d77a4bedba96e979d8b4ebfe1"
           (list "https://github.com/ibara/yacc/releases/download/oyacc-6.6/oyacc-6.6.tar.gz") "source")
   (source "bash-2.05b.tar.gz" "ba03d412998cc54bd0b0f2d6c32100967d3137098affdc2d32e6e7c11b163fe4"
           (gnu-mirror "bash/bash-2.05b.tar.gz") "source")
   (live-bootstrap-kaem-step "make-3.82" "make-3.82" (list "make-3.82.tar.bz2")
                             make-3.82-kaem kaem-tools-0 (list))
   (live-bootstrap-kaem-step "patch-2.5.9" "patch-2.5.9" (list "patch-2.5.9.tar.gz")
                             patch-2.5.9-kaem kaem-tools-1 (list))
   (live-bootstrap-kaem-step "gzip-1.2.4" "gzip-1.2.4" (list "gzip-1.2.4.tar.gz")
                             gzip-1.2.4-kaem kaem-tools-2 (list))
   (live-bootstrap-kaem-step "tar-1.12" "tar-1.12" (list "tar-1.12.tar.gz")
                             tar-1.12-kaem kaem-tools-3 (list))
   (live-bootstrap-kaem-step "sed-4.0.9" "sed-4.0.9" (list "sed-4.0.9.tar.gz")
                             sed-4.0.9-kaem kaem-tools-4 (list))
   (live-bootstrap-kaem-step "bzip2-1.0.8" "bzip2-1.0.8" (list "bzip2-1.0.8.tar.gz")
                             bzip2-1.0.8-kaem kaem-tools-5 (list))
   (live-bootstrap-kaem-step "coreutils-5.0" "coreutils-5.0" (list "coreutils-5.0.tar.bz2")
                             coreutils-5.0-kaem kaem-tools-6 (list))
   (live-bootstrap-kaem-step "oyacc-6.6" "oyacc-6.6" (list "oyacc-6.6.tar.gz")
                             oyacc-6.6-kaem kaem-tools-7 (list))
   (live-bootstrap-kaem-step "bash-2.05b" "bash-2.05b" (list "bash-2.05b.tar.gz")
                             bash-2.05b-kaem kaem-tools-8 (list))))

;; Checks against live-bootstrap's x86 builds of the same steps
;; (steps/<step>/<step>.checksums at the pinned commit). Excluded because
;; they embed this store's paths: bin/make (its PREFIX), bin/bzip2 and
;; bin/bunzip2 (debug-info header paths) and coreutils' bin/printf (LIBDIR).
(define patch-2.5.9-answers
  "1df3686b48c3157af46f904c05a3f437abd10e2f52326a5adb4f188e114bb479  bin/patch\n")
(define gzip-1.2.4-answers
  "6c7b976d399641312bd19eb463025a571d5db76cad7e61b038382d8b509e07aa  bin/gzip\n")
(define tar-1.12-answers
  "91f78f1cdb4b985e1e414099ef955ac6440bbd31d7f947043623f8616f7ff9d4  bin/tar\n")
(define sed-4.0.9-answers
  "dea012b76af24edfd3358da090b2de9c6d88cd843f8326f7be2cdd5d7acdf124  bin/sed\n")
(define coreutils-5.0-answers
  "48c92b89094d33aa05d23449b7a7b059516a1052343dda22f890997d7f297f7c  bin/install\ncaee4a4ce7342e545f9e878d4e95a489452449e62337f3b7944c40f46c89d4b0  bin/basename\n04ea87bfa666e4fe58e9c95246b8be453069917eb163d55a377db2cc82095ddb  bin/cat\n2b93a5e4689a29b58bad207e4c3492a7522c49014201864a8cdec73f324a8efb  bin/chmod\n7607278b38adf746ab94c9159eb85e1d36010bf06d6f7af1acff205e16c7a171  bin/cksum\ncff0c7f578ceedb896e522ebe50f2355244fdabcf86d85019d3c9ccc46780def  bin/cp\n3a8d0af695452fe7838b527f12325dbd332ba993262118823e34099853ea728d  bin/csplit\n55b03ab38b6910272f29f1e198d23f34b1441f7233290fdbc82cbd3115189f1e  bin/cut\n2918b5f64b08544786db6386bd62f40e4f4aeedf7bbef4c5befa81db36a34a3a  bin/dirname\n4d75fea6a756d91e2c2980b33308d81bfef238fcf812a1054ba3ef67bb4abfe0  bin/echo\n000836b4a37b074567bff555ad05f47c0c0e9cb8c33ae213d580ebd2c8daffa1  bin/expand\nff8e1a6f0b6d30a82e0c0365ca1ebfd5055ae03c0d35743c6f76023d56b7e347  bin/expr\nd50ffb98c4247b5ea4955e78ea6bd09fd321d8e3644c12a014cea9fbc6629664  bin/factor\n6f87b0cdafa101abcb2191e8856c6d29f6ea001cac4c7338ae545722f83ba0d1  bin/false\nb2a8f67785b6c8548dd193ebaffb23487c898de2d36f7efd4e84fca44aa4b33f  bin/fmt\ned8afbd516a7ab0d176e361075c956acbd966826b946f263d3f168417bae850a  bin/fold\n2076aff7dee510205b97dfe7153a5960762b15b95dee372c3d230fdb10ab07ef  bin/head\n21f3e0ee8646914a74ff095a7a0498321f33f9e667b6117147ca2d4efb2bf575  bin/hostname\nf452eecb99db61cf7f3603d4563608ea4adc5d7cecd90928d220c56d21ef7463  bin/id\n01f68af7b7df642e9e829ceb04c519489f8852b588e2e605e10476e528d557ef  bin/join\nb67961ba055a48156b1d4bee263cb18e76db62b4bd251ee9c93054c5b6e2f1c5  bin/kill\n74e68f27183077ec0366ca4ffeb0fcab6831c4933c49d0cef2a727b96bc42772  bin/link\n78ecc7648060b63c0145d1809ebf743dd3208f2d5bc6e91d392fcba75f88a1a1  bin/ln\n0514827d453d36f8e81d81f1199400579bf3d4750058a514ef9285029b606913  bin/logname\nc85847e076d1eabbb0191a7d5d275d9fa9431791db5c8af3ced3e4b756624517  bin/mkfifo\ncc1712c992fcd4e58ac7dfc118c29583ffb099ddeee1e5c56e13764a6bbd93b2  bin/mkdir\n21e6a4461fde55cb3273230a1bfd9f18596cfc9c6d6bf18b371a8d2ddf80d6fe  bin/mknod\n8c37b4dcd5ccad6bce3e4a073dd0e4cd080cbf266469b6148432531811c90228  bin/nl\n3f254d409414dfc2ea2601005bd56a68fbeae0c239fba1212ff30a131e5347f5  bin/od\n3a4b6c1ece734d412ee9c8d4866d37e48d17d59cda891543023f4f0371f68184  bin/paste\nb517d98a2ae1ab64e1884fbd2583ca1528bc6d117b6168a437541a3db44553c5  bin/pathchk\n98187b622fdc5a39de3762a1170b16f0284ae6c1c6cea284d77d03b4054e3ea5  bin/pr\n7c1101ec8bda5130fd4cfb92c7d9357f925ba1fc3aae8061e18d4493ca6d5daf  bin/ptx\naf8b042ac027a7e5098dd4cb09311316a0f8c3163085d01324bf4173eed57468  bin/pwd\neea6f557e6b40d6970fe2fb8e45d4f666bbbbf959271e1f8eb1c77c7d3100250  bin/readlink\nf980c2f26dff4a6de665eb86c875195d99d43bb755993f38a6602e2a1f4e1f7c  bin/rmdir\n8bf0e22f518db622b720d9013888c8d8930b54c635b7dae19c8e9db997083f5b  bin/seq\n4058f4678470d24909f0d40fa8d623340cfa3b1f02039a10aaf04b2a92b55c4b  bin/sleep\n65ff1dd08754e45f10612ebcd23528df83abcbcd82c991dd8b24051d5b659d35  bin/sort\n04d32be18d3ffebebf7fa9747b6829bf437ea1988a4723dddee0f3dda1691eb4  bin/split\nb41f39b94c1d09559e7ca1b015931ec3497628a06f9aef400defa3a9ee7ed70c  bin/sum\ne19e0c598e91f3f004b00dca1287a88bb036e1a588a0cfc3ebc4f79d510af18b  bin/tail\ndc6f9702883f8336f6cc082e76c24d0c03223af83ca95f7b25f8f14538727450  bin/tee\nc3b03a4dd3d2b97fa3afa472c405b4eeacb67420c6f5848b0bf64e51c3170b35  bin/tr\n4a6d91e670ef0809a736112607b7ad6826ba2362fa371d5079900a2fc7477169  bin/tsort\n83f895c5758a90f51ff169add42df176db17a57b335344c7544c1b23c26bfe8c  bin/unexpand\na902f90b0525dd4872e95c0f26dfcdffa24fd27b690b8683a9a780855354b060  bin/uniq\n57ccda92a9b73860db5c2abbd2bdb02aa9bcc6a393a1d83b6409b32c706fca3c  bin/unlink\nddcfd4ecbc5101636bc064e8881d0a60ae05484cb919f85f0ae1980926c351de  bin/wc\nd28c9f9085183fcb2d3f6bd9433b87d2457b160f795c58080f253c2225bf8686  bin/whoami\n6ba0d0b65f8e9c34aafc734810310d0e3249157ab37aa6c34579688ac580ac33  bin/tac\n543f094dc9a1de4ce490d78c68d1a0a93412d1e22366602d31c4fd27372a7328  bin/test\n7c0aa3d8f79a0963bbf746ad276a9730f91fecdbedb8f05fa864d3721aa2f9a5  bin/touch\na0e5a7957b9ef8e9fb7e5ebf22e19a67cd99cd2e6ed76ff81b97a609d2f4dd49  bin/true\n97a597874b860bf65e0498bdc84c58d4ef0aadd5487bb899b579918796d287be  bin/yes\n2c6493dc772d6bf409e94ca946925b4e490af7d5cc211237764633bfa3642bf9  bin/ls\na307408a38ec79151f521e9219dd915730bd21621f3062190fa5e292b7477492  bin/md5sum\n48b5f24bdac7244d0ada19d44e8599a16515517cffc7edb031f38e383895c049  bin/mv\n3adcdc690cb75bd29fe4652e4e746ef3f33c2fa63b0d928bcf5854000b5fff39  bin/rm\n957eabb24fe9b6be250bd1321e0ccc52c9d031caeb5098c183c8152e696aebc6  bin/sha1sum\n")
(define oyacc-6.6-answers
  "95bd6f5a34ee238c3cc119a059c4991d52b6821c702de5ddc503d1435e4fd4bd  bin/yacc\n9d3a06dbcf75c3098dba17fab4e013bf91c78be163387b1f23862c2171b1b2c0  bin/yyfix\n")
(define bash-2.05b-answers
  "556d874e7ccfce0adda5043b337a2791392ac76f481fe51c397ed0b8b62e006e  bin/bash\n")
(define kaem-tools-checks
  (declarations
   kaem-tools
   (live-bootstrap-check "patch-2.5.9-check" "patch-2.5.9" patch-2.5.9-answers)
   (live-bootstrap-check "gzip-1.2.4-check" "gzip-1.2.4" gzip-1.2.4-answers)
   (live-bootstrap-check "tar-1.12-check" "tar-1.12" tar-1.12-answers)
   (live-bootstrap-check "sed-4.0.9-check" "sed-4.0.9" sed-4.0.9-answers)
   (live-bootstrap-check "coreutils-5.0-check" "coreutils-5.0" coreutils-5.0-answers)
   (live-bootstrap-check "oyacc-6.6-check" "oyacc-6.6" oyacc-6.6-answers)
   (live-bootstrap-check "bash-2.05b-check" "bash-2.05b" bash-2.05b-answers)))
