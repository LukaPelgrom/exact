# What still makes text edits dear

**Status** Open · 2026-12-23

**Systems** Incremental layout (`layout/api/src/incremental/revalidate.rs`), the fast path's records

**Related** LLP 1186.001

## An edit goes on when only a baseline or the overflow moves

An edit lays out the boxes around it one by one, from the inside, until one gives the same answer as
before. The answer includes the box's baselines and how far its content overflows, so a box that
keeps its size still sends the edit on when only one of those changed. Often no box above reads it:
each passes it on, and the edit lays out all of them.

Counted on the benchmark trees without the three largest, 10,728 text edits. Each row is what differed
where a box could not keep its answer:

| What differs | Boxes |
|---|---|
| The width or height its content asks for | 8,626 |
| Its size | 1,436 |
| Only its baselines, its overflow, or both | 252 |

The last are rare and come in runs. In `feed-android`, edit 33 makes a text overflow a box of fixed
height further, and the edit lays out 11 boxes one after the other. None changes its size. In edit
39 the last baseline moves, and it lays out six. Most are in `chat-mac` (45 in 104 edits),
`profile-ios`, `rendering-sample-mac`, `feed-android` (about 20 in 56 each) and `grid400` (57 in 392).

To end these runs, an edit would write the new baselines and overflow into the layouts above without
laying those boxes out. That changes how layouts are stored.

## An edit lays out alone boxes that are sure to change

A block or a column without a height of its own grows with its children. An edit that changes a height
could pass such a box and lay it out with the box above. A wrong guess costs a layout, never a wrong box.

Tried on the same 10,728 edits: 250 guesses, 4 of them wrong. It takes 33 more lines. Over
48 edits in each tree it saves 0.16% of the instructions, nearly all of them in two trees. `rendering-sample-mac`'s edits cost 11% less on average
and `feed-android`'s 4%, where these gain most among the dearest:

| Edit in `feed-android` | Instructions | With the guess |
|---|---|---|
| 8 | 626,258 | 590,562 |
| 49 | 469,766 | 389,841 |
| 105 | 441,378 | 369,979 |

It is left out for now, as the gain does not pay for the lines.

## Exact content widths in the record make edits dearer

A fast run that sizes a container by its content records less of it than it read, and leaves a note, so
an edit below goes on to the box above (LLP 1186, "Which boxes the fast path leaves"). Recording the
content widths read of every box inside, for containers in a row, removes the note there and gives right
boxes: 210,000 random trees and 387,898 edits aimed at records that lack an entry left none stale.
It costs more than the note:

| Single text edits on the 78 benchmark trees | With the note | With every width |
|---|---|---|
| Edits dearer than in the engine compared with | 246 of 3,636 | 282 |
| Instructions above it, over those edits | 18.66M | 24.97M |
| Sum of all edits | | +7.8%, 33 trees over +1% |
| `chat-desktop` | 85,364 on average | 141,577 |

An exact width stops holding with every edit that changes it, also where the layout around it does not
change. One edit in `chat-desktop` asked 3 questions and stopped, in 33,000 instructions. With the
widths recorded, the general solver measures them again and two rows are laid out again: 254,000.

Letting the fast path answer those width questions in a run that records would not make up for it. Over
the 246 edits the general solver spends 4.50M on width questions the fast path could answer. The fast
path takes 1.75M for the same ones, before it records anything. That leaves at most 2.67M of the 18.49M
that these edits cost above that engine on the main of 2026-12-23.
