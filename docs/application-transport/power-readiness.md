# Connect power test runbook

Use only the isolated provider fixture, synthetic grants and a disposable
machine. The test writes a witness on the machine being tested. The
development host keeps the independent observations. Leave both the
normal administration path and the observer powered.

## Preparation completed on 1 January 2027

From `docs/application-transport/providers`, with the musl compiler and
target available, these commands prepare temporary files and close all
databases normally.

```sh
v=../../../target/connect-vm
python3 power-cut.py --prepare-only "$v/vmlinuz" "$v/busybox" "$v/libc.so"
bash physical-checkpoint.sh ssh-ruix1 ruix1 rehearse
```

The first command checked the initramfs contents and a new ext4 image,
then ran the fixture locally. It did not boot the guest. The second ran
five separate processes on the physical SSD under UID and GID 65534,
received `RECOVERY-PASSED` and removed its temporary directory.
The two-host suite also passed all 24 cases. These results establish
clean restart behavior only.

## VM results, 1 January 2027

Two five-boot sequences passed. Each used a fresh ext4 image and stopped
QEMU at each of the four checkpoints below before the final recovery.
The guest used virtio with `cache=none`. Three more fresh images tested
continuous reservations for one grant.

```sh
python3 power-cut.py "$v/vmlinuz" "$v/busybox" "$v/libc.so"
for n in 8 64 160; do
    python3 power-cut.py --under-load "$n" "$v/vmlinuz" "$v/busybox" "$v/libc.so" || break
done
```

| Complete acknowledgements on host | Recovered reservations | Reaccepted replays |
| ---: | ---: | ---: |
| 8 | 8 | 0 |
| 64 | 64 | 0 |
| 160 | 160 | 0 |

The writer kept issuing reservations after each acknowledgement. The host
stopped QEMU on seeing the requested serial line. After restart the guest
checked the quota counter against all 256 possible rows before replaying
the recovered IDs and accepting the first unused ID. One additional
unacknowledged commit is allowed because the writer issues one request
at a time. These trials establish neither the exact point within a disk
write nor durability across physical SSD cache loss.

## Physical results, 1 January 2027

One sequence passed on the internal SSD with Linux 6.12.121, ext4 and
write-back caching. A clean reboot selected generation 3. An operator
then removed power for ten seconds at each of four acknowledged markers.
The observer matched the markers to five distinct boot IDs, checked the
probe hash, and verified generation 3, a read-write mount and six running
services with zero restarts after every boot.

The witness refused stale ownership, preserved phone retirement and
blocked admission during a pending takeover. After accounting for the
stopped holder, the check refused reuse of its permit and all seven laptop
IDs, admitted the eighth and refused the ninth. The probe reported
`RECOVERY-PASSED`. The ext4 error counter read zero. All 24 two-host
cases passed again and the disposable probe directory was removed.

This run covered a single witness on one SSD after acknowledged writes.
Manual cuts allow time for background flushing. The physical trial did
not target an in-flight write or interrupt a separate application database.

## Before interrupting physical power

1. Confirm the [disposable guest test](roadmap.md#abrupt-guest-shutdown)
   passed on the intended source revision. A guest stop leaves the host powered.
2. Arrange local console and power access, recovery media and a verified
   backup or reinstall path. Confirm the target is expendable. The test
   directory on this machine shares the OS filesystem. A physical cut
   can damage unrelated data. Prefer a separate test drive if available.
3. Resolve the boot selection before physical testing. Verify the intended
   generation with a planned clean boot, pinned SSH reconnect and
   `/sbin/ruix ctl status` before staging a trial. Stop on an unexpected
   host key, changed storage mount, service failure or missing recovery
   access. Confirm the private machine configuration is backed up.
4. Record the hostname, generation, filesystem, disk cache settings, boot
   ID, probe hash and directory outside the target. Keep the witness
   directory on persistent storage. Check that no other workload uses
   the test account. Stop if the test binary or directory changes.

## Manual physical trial

Only after the above checks, run `bash physical-checkpoint.sh ssh-ruix1 ruix1 stage`
once. Save its printed directory as `dir` and retain the hash. Use the
same directory throughout. Run one command at a time from the observer.

```sh
bash physical-checkpoint.sh ssh-ruix1 ruix1 "$step" "$dir"
```

| Step | Evidence required |
| --- | --- |
| `write` | Six laptop reservations and the first ownership claim committed. |
| `advance` | The old claim failed and the next owner committed phone retirement. |
| `reserve` | The next owner saw retirement and spent a seventh laptop ID. |
| `hold` | A separate synthetic permit remained active with a pending takeover. |
| `check` | The pending barrier survived. After the previous process was known dead, recovery preserved the spent permit, refused all seven replays and enforced the laptop quota. |

For the first four steps, wait for the exact `MANUAL-READY` line with
the current step and boot ID. Save it off-host while the process remains
parked. Only then perform the planned manual interruption. After each
restart verify the machine, new boot ID, generation and filesystem before
proceeding. The script cannot switch power. Losing SSH alone proves
nothing. A changed boot ID alone cannot distinguish a cut from a reboot.

The final step must report `RECOVERY-PASSED` and one passing test with
successful SSH exit. Leave power on. Preserve logs and inspect service
and filesystem health. On a missing marker, ambiguous outcome, repeated
boot ID or error, stop and preserve the directory for diagnosis. Never
skip a phase, recreate the database in place or clear a permit by hand.
Remove only the recorded disposable directory after collecting evidence.

This sequence covers acknowledged witness transactions. Separate future
trials must address interruption during writes, application storage loss
and rollback of both stores. The application and the witness in the
gateway-loss simulation share one physical failure domain.
