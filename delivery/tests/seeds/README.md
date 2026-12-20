Run `cargo test -p exact-delivery --test seeds` after editing delivery sources.
It checks every patch, including those for other platforms, and lists any
that fail to apply or need an offset. Refresh those patches at the current
source lines.

Run `cargo test -p exact-delivery --test seeds -- --ignored --nocapture`
to verify the mutations. The harness applies and reverses each patch at
its recorded lines in a temporary copy of the delivery and trust sources.
Each named test must pass before the mutation, compile with it and fail at
the expected assertion. Run on Linux with `strace` to cover all cases.

The patches cover trust and bootstrap, publication and collection, migration
recovery, store races, and launch ownership and resumption. The launch work
check seeds a directory scan, a manifest read, a receipt walk, a second boot
record read, a trust read after a clock floor raise, and reads from oversized
receipts and checkpoints.
