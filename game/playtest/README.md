# Playtest sessions

To play a game from the terminal, read
[Playtest a game from the terminal](../guide/PLAYTEST.md). It covers the
requests, the adapter and the comparison of two runs. These are notes for people
who change this crate.

Export covers completed ticks. If the recorder refuses an input, export fails
and leaves the session unchanged.

`replay_capsule` replays both runs on this build over the same tick range and
hash interval. Each must fit the comparison step budget (6,000 ticks by
default). For a difference confined to inputs, `detail` shows the first changed
frame and event, both numbered from zero. Even if a later turn corrects the
position and the final hashes agree, the recorded prefixes still locate the
first difference.
