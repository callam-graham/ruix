# Build host and substitutes

A homelab can build on one machine and have the others download what it
built, instead of each building for itself.
`scheme/systems/builder.scm` is an example.

## The daemon

```scheme
(service ruix-daemon-service-type
         (ruix-daemon-configuration
          (substitute-server "http://builder.home.arpa:8080" "<builder's public key>")
          (substitute-server "https://github.com/callam-graham/ruix/releases/download/substitutes-r6"
                             "<a key from keys/substitutes.pub>")))
```

`ruix-daemon-service-type` (`scheme/lib/services/ruix.scm`) runs `ruix
daemon` on the machine's store `/ruix`. Every user of the machine builds
through it, in Bubblewrap sandboxes, as the `ruix-daemon` account. It
downloads from the substitute servers given, in order, and accepts only
outputs signed by one of their keys and matching their content hash.
Without servers it builds everything itself. Add `ruix-self` (for
Bubblewrap) to the definitions.

## Serving substitutes

```scheme
(service substitute-server-service-type
         (substitute-server-configuration
          (substitute-port 8080)
          (substitute-interfaces "lan" "wg0")))
```

The substitute server signs and publishes every output of the machine's
store, with its closure, into `/var/lib/ruix-substitutes`. It does this
every five minutes (`(substitute-interval seconds)` changes that) and
serves the directory over HTTP (`ruix serve`). Signatures are post-quantum (ML-DSA-65
with Ed25519), and clients check them and each output's content hash, so
plain HTTP carries nothing a client would accept unsigned. Its port is
opened on the interfaces given, or on every interface without
`substitute-interfaces`. It runs as the `ruix-substitutes` account.

Its key is a secret:

```sh
ruix substitute-key generate builder-1 --secret-out DIR/ruix-substitutes/secret-key
ruix deploy <generation> --target root@builder ... --secrets DIR
```

`substitute-key generate` prints the public key. The other machines list
it in their `ruix-daemon-configuration`, as above.

Outputs one machine builds are downloaded by the others only if the build
host has them in its store. Build there first (for example `ruix system
build` of the other machine's configuration, on the build host), then
deploy or switch on the other machine.
