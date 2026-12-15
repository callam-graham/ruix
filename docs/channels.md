# Channels and configuration files

Roadmap Phase 9. A channel is a Git repository of Steel recipes. `ruix
pull` fetches the configured channels, authenticates every new commit and
records the commits as a new *pull generation*. Recipe commands read a
channel's recipes with `--channel <name>`. Derivation IDs do not depend on
where the recipes are on disk, so the outputs CI built and published as
substitutes for a commit are found by anyone who pulls that commit.

## Configuration and state

| Directory | Default | Holds |
|---|---|---|
| Configuration | `$RUIX_CONFIG_DIR`, else `$XDG_CONFIG_HOME/ruix`, else `~/.config/ruix` | `channels`, `substitutes` |
| State | `$RUIX_STATE_DIR`, else `$XDG_STATE_HOME/ruix`, else `~/.local/state/ruix` | channel repositories, exported recipes, pull generations |

Both files use the same format: `[section]` or `[section <name>]`
headers, `key = value` lines, and `#` comment lines.

### `channels`

```text
[channel ruix]
url = https://github.com/callam-graham/ruix.git
branch = main
introduction = <full commit ID>
signer = SHA256:<fingerprint of the key that signed it>
```

`branch` defaults to `main`. An optional `commit = <id>` pins the channel
to that commit instead of the branch head.

### `substitutes`

```text
[substitutes]
url = https://github.com/callam-graham/ruix/releases/download/substitutes-r2
url = https://github.com/callam-graham/ruix/releases/download/substitutes-r3
trusted-key = ruix-github-1:<base64 public key>
```

`ruix build` uses this file when it exists, and prints
`ruix: substitutes from <file>`. `--substitutes <file>` names another file,
`--substitute-urls`/`--trusted-keys` override both, and `--no-substitutes`
builds everything locally. Releases are deduplicated across the
`substitutes-*` tags, so list every release.

## The ruix channel

This repository is itself a channel, introduced at commit `a112bb19`
(2026-12-10) and signed by the development host's hybrid post-quantum key
`ruix-dev-2` (`ssh-mldsa44-ed25519`; `.ruix-authorizations`; the
introduction is in `keys/channel-introduction`). It was introduced at
`1405cca1` (2026-12-09) with the classical key `ruix-dev-1` until the
Phase 14 rotation: `903e9e9`, the last commit `ruix-dev-1` signed, made
`ruix-dev-2` the only authorised key.
`ruix-dev-3`, the maintainer's workstation, was authorised beside it on
2026-12-14.

```text
[channel ruix]
url = https://github.com/callam-graham/ruix.git
branch = main
introduction = a112bb19b3e084e11e4ad364fa509376edcee76d
signer = SHA256:9fsDN4cKlCs7dboIgHPUzIsfP0jipOmdOlKgYUG/wI4
```

So every commit on `main` from then on must be SSH-signed by an
authorised key. Changes cannot be merged through GitHub's web interface.
`bootstrap/test-channel.sh` (and the `channel.yml` workflow, on a GitHub
runner) pulls the channel into fresh directories and checks rollback. It
also checks that a fork's unsigned and unauthorised commits are refused,
and prints the IR hash of every chain module.

## Commands

```sh
ruix pull [--channels <file>] [--commit <channel>=<commit>]... [--allow-downgrades]
ruix pull --list-generations | --rollback | --switch-generation <n>
ruix describe [--format text|lock] [--generation <n>]
ruix time-machine [--channels <file>] [--commit <channel>=<commit>]... -- <command>...
ruix eval|build|seeds|system build --channel <name> <module.scm> ...
ruix check-recipes|check-repo --channel <name> [--scheme <dir>]
```

- **`pull`** fetches each channel's branch (or pinned commit) and
  authenticates it. The new commit must also descend from the channel's
  current commit; `--allow-downgrades` permits moving back. It then
  exports the recipes and records a new generation. If nothing changed,
  no generation is added. A refused pull leaves the current generation as
  it was.
- **`pull --rollback`** switches to the previous generation;
  `--switch-generation` switches to any generation. Generations keep
  their recipes: every commit they use is pinned in the channel
  repository and exported under `trees/`.
- **`describe`** prints the current generation's channels. `--format
  lock` prints its lock file, which `time-machine --channels` and `pull
  --channels` accept on any machine.
- **`time-machine`** authenticates the given commits and runs one command
  with their recipes, without changing the current generation. It starts
  from `--channels`, or else the current generation, or else the
  `channels` file, and then applies the `--commit` pins. With a single
  channel, `--channel` is implied. Unlike Guix, the command runs with the
  *current* ruix binary: ruix is not yet built from its own channel.
- **`--channel <name>`** makes relative module paths (and `--scheme`, which
  defaults to `scheme`) refer to that channel's recipes in the current
  generation, or in the time-machine set.

## Authentication

This follows Guix's channel authentication (`guix git authenticate`):

- A channel's **introduction** is a commit and the fingerprint of the key
  that signed it. It is distributed with the channel's configuration,
  just as Guix distributes `make-channel-introduction`.
- **`.ruix-authorizations`**, at the top of the repository, lists the keys
  allowed to sign commits. Each line is an OpenSSH public key: a hybrid
  post-quantum key, `ssh-mldsa44-ed25519 <base64> [comment]` (OpenSSH
  10.6; ML-DSA-44 and Ed25519, both of which must verify), or a classical
  `ssh-ed25519` key.
- The introductory commit must be signed by the introduction's key, and
  that key must be listed in the commit's own `.ruix-authorizations`.
- **Every later commit** must be signed by a key listed in the
  `.ruix-authorizations` of *each* of its parents. So only an
  already-authorised key can add or remove keys, and a new key cannot
  authorise itself.
- Every commit after the introduction must descend from it. A root
  commit or a merge of unrelated history is refused.
- **Signatures** are Git's SSH signatures (`gpg.format=ssh`, namespace
  `git`). Only `ssh-mldsa44-ed25519` and `ssh-ed25519` keys are
  accepted.
  - A channel whose **introduction is signed by a hybrid key accepts only
    hybrid signatures** after it, even from classical keys still listed.
  - Migrating a channel: commit (signed by the current key) an
    `.ruix-authorizations` that lists only hybrid keys, then move the
    introduction to a commit signed by a hybrid key. Users who already
    pulled keep authenticating, as each commit needs only its parents'
    keys, and new users never depend on a classical signature.

  ruix verifies signatures itself, over
  the commit object without its `gpgsig` header, without calling
  `ssh-keygen` or `gpg`. OpenPGP-signed commits are refused. That includes
  commits made in GitHub's web interface, which GitHub signs with its own
  OpenPGP key. So commits to a channel branch must be made and signed
  locally.
- Authenticated commits are cached per introduction (under
  `repos/<url hash>/authenticated/`), so each pull checks only new
  commits.

The host's `git` fetches and reads the repositories. ruix checks every
signature and authorisation itself, but trusts `git` to return the objects
it asks for.

To sign a channel's commits with an SSH key:

```sh
git config gpg.format ssh
git config user.signingkey ~/.ssh/<key>
git config commit.gpgsign true
ssh-keygen -l -E sha256 -f ~/.ssh/<key>.pub   # the introduction's signer
```

## State layout

```text
<state>/repos/<sha256 of url>/   bare repository; refs/ruix/pinned/<commit>
<state>/trees/<commit>/          exported recipes
<state>/pulls/<n>.json           lock file of generation n (ruix-channels-lock-v1)
<state>/pulls/current -> <n>.json
<state>/lock                     held while a command uses the state
```
