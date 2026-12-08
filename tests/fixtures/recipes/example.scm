;; Uses the recorded Phase 1 development fixture; import it before building.
(module
  (origin "fixture" "13e0f89438b25f503eb01e9eb60f4582417a7152d0c12b83643162bb6d5a48ef")
  (text-file "example-a" "x86_64-unknown-linux-gnu" "fixture" "hello from ruix\n")
  (copy-file "example-b" "x86_64-unknown-linux-gnu" "fixture" "example-a")
  (root "example-b" "out"))
