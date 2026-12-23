<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Playtest a game from the terminal

`game/dev/playtest.mjs` plays a game one request at a time. Each request is a
line of JSON, and so is each reply. The clock moves only when you ask it to, so
the same requests always produce the same world. Use it to script a check, to
let an agent play, or to find the tick where two runs differ.

The commands below run from the root of an engine checkout, with
[the pinned Bun](../GUIDE.md#pinned-bun). The examples drive Drift, a small
game in the checkout.

## Play a session

Build Drift's playtest program, then send it three requests:

```sh
cargo build --manifest-path game/Cargo.toml -p exact-game-drift --example playtest
drift=game/target/debug/examples/playtest
bun game/dev/playtest.mjs --bin "$drift" --script - <<'EOF'
{"op":"step","ticks":4}
{"op":"input","kind":"press","action":"right"}
{"op":"step","ticks":6}
EOF
```

Each reply gives the tick and the result. The last one is:

```json
{"ok":true,"tick":"10","data":{"start_tick":"4","end_tick":"10","ticks_run":6,"world_hash":"0x4a0fa90d8912602f","stopped_by":"completed_steps"}}
```

`world_hash` covers the saved state at this tick. Two runs can reach the same
state by different paths. Input waits for the next tick, so step after the
last input to include it.

`--script` takes a file or `-` for standard input, and the whole script plays
one session. For one request, put it on the command line, as in
`bun game/dev/playtest.mjs --bin "$drift" step 4`. Each command line starts a
new session at tick 0. The program exits with 0 only when every reply is
`"ok":true`.

## Add playtesting to your game

Add `exact-game-playtest` to the game's `[dev-dependencies]` and create
`examples/playtest.rs`. An adapter names the facts that a script can read:

```rust
use exact_game_core::Read;
use exact_game_drift::{interactive, SEED};
use exact_game_playtest::{run_stdio_jsonl, FactValue, OrderedMap, PlaytestAdapter, PlaytestSession};
use std::io::{self, BufReader, BufWriter};

#[derive(Clone, Default)]
struct Facts;

impl PlaytestAdapter<interactive::Drift> for Facts {
    fn observe_facts(&self, read: &Read<'_>, out: &mut OrderedMap<String, FactValue>) {
        out.insert("tick".into(), FactValue::Int(read.tick().0 as i64));
    }
}

fn main() {
    let args = interactive::Args::default();
    let mut session = PlaytestSession::<interactive::Drift, _>::new(args, SEED, interactive::IDENTITY, Facts)
        .expect("the session starts");
    let (stdin, stdout) = (io::stdin(), io::stdout());
    run_stdio_jsonl(&mut session, BufReader::new(stdin.lock()), BufWriter::new(stdout.lock()))
        .expect("the session ends");
}
```

Replace the game, its arguments, seed and identity with yours. A fact is a
`Bool`, an `Int`, a `Milli` (thousandths, for exact fractions) or a `Text`.
`NoopAdapter` works for a game with no facts. Implement `tick_events` to name
events that a script can wait for.

## Requests

| `op` | Fields | What it does |
| --- | --- | --- |
| `step` | `ticks` | Runs that many ticks |
| `run_until` | `stop`, `max_ticks` | Runs until a [condition](#run-until-something-happens) holds |
| `input` | `kind` and its fields | Queues [input](#send-input) for the next tick |
| `observe` | `mask` | Reads the session: `state`, `facts`, `facts_delta`, `events`, `looks`, `audio` or `screenshot` |
| `checkpoint`, `restore` | `name` | Keeps the world under a name, and returns to it |
| `export_save` | | Returns the save as base64 |
| `export_drive` | | Returns the inputs so far as a drive, in hex |
| `export_capsule` | | Returns the run as a [replay capsule](../replay/REPLAY.md) in base64 |
| `replay_capsule` | `capsule_b64`, `baseline_capsule_b64` | Replays a run, or [compares two](#find-the-first-tick-where-two-runs-differ) |
| `verify_held_save` | `save_b64`, `ticks`, `actions`, `baseline_save_b64` | Opens a save from an earlier build in this one |
| `pick_pixel` | `x`, `y`, `view` | Names the entity drawn at a pixel |
| `batch` | `steps`, `stop_on_error` | Runs several requests and returns one reply |

On the command line, write the multi-word names with hyphens, such as
`run-until` (except `click_owner`, which keeps its underscore).

`looks`, `audio` and `screenshot` need a provider that the program attaches
with `with_look_provider`, `with_audio_probe` or `with_frame_capture`.
`pick_pixel` needs an adapter that implements `build_id_scene`. See [pick what
is under a pixel](CRATES.md#pick-what-is-under-a-pixel).

`verify_held_save` answers with an `outcome`: `continued` when this build
adopts the save as it is, `restored` when it migrates it, and `restarted` when
it cannot read it and starts again.

A session has these limits:

| Limit | Value |
| --- | --- |
| Ticks in one `step` or `run_until` | 6,000 |
| Named checkpoints | 32 |
| Events kept until the next `observe` | 512 |
| One request line | 64 KiB |

A checkpoint shares the world's memory until something changes, so taking one
costs the same for a large world as for a small one. You can restore the same
name many times to try several branches from one tick.

### Send input

| `kind` | Fields |
| --- | --- |
| `press`, `release` | `action` |
| `tap` | `action`, `hold_ticks` |
| `axis` | `name`, `value` as `[x, y]` |
| `pointer` | `phase` (`down`, `move`, `up` or `cancel`), `x`, `y` |
| `drag` | `from`, `to`, `steps` |
| `flick` | `from`, then `to` or `velocity_px_s` |
| `detent_drag` | `from`, `to`, `steps`, `hold_ticks` |
| `longpress` | `at` or `entity`, `hold_ticks` |
| `click_owner` | `entity`, `hold_ticks` |
| `message` | `topic`, `payload_hex` |
| `release_all`, `reset_input` | |

Add `player` for a player other than 0. Pointer positions are pixels in a view
of 1,280 by 720 unless you pass `view_width` and `view_height`. `entity` is a
two-element array `[index, generation]`, and `click_owner` or `longpress` with
`entity` needs a look provider attached with `with_look_provider`.

With `--bin`, a `drag`, `flick`, `detent_drag`, `longpress`, `click_owner`
or `tap` can span several ticks. To stop one partway through, send
`{"op":"input","kind":"reset_input"}`. The game receives any sample already
due for the next tick, then a cancellation at each active pointer's last
position and a release for each held action. The session drops the rest of
that player's queued input. Other players keep theirs.

Use a named checkpoint to resume a gesture. An exported save or drive
includes input due for the next tick and omits later samples. A replay
capsule covers only completed ticks.

### Run until something happens

`stop` holds one condition:

| Condition | Stops when |
| --- | --- |
| `{"ticks":60}` | That many ticks have run |
| `{"event":"landed"}` | The adapter names the event |
| `{"paused_is":true}` | The world is paused, or not |
| `{"fact_changed":"lives"}` | The fact differs from its value at the start |
| `{"fact_threshold":{"key":"distance_mm","cmp":"lt","int":500}}` | The comparison holds. Use `"int"` or `"milli"`. `cmp` is `lt`, `le`, `eq`, `ne`, `ge` or `gt` |
| `{"any":[...]}` | Any of the listed conditions holds |

The reply's `stopped_by` says which one (or `"paused"` if the world pauses
before a tick can run). If none holds within `max_ticks`, it says the budget
was reached.

### Read a refusal

A request that cannot run changes nothing and says why:

```json
{"ok":false,"tick":"4","refused":"unknown_checkpoint","phase":"validate","may_have_applied":false,"message":"unknown checkpoint 'missing'; fix: save the checkpoint before restoring it"}
```

When `may_have_applied` is `true`, part of a `batch` ran before the refusal.
Restore a checkpoint before you try again.

## Find the first tick where two runs differ

Record a run that turns right and a run that turns left, then compare them.
This uses `jq` to keep each capsule from the last reply.

```sh
record_drift() {
  bun game/dev/playtest.mjs --bin "$drift" --script - <<EOF | jq -ser '.[-1].data.capsule_b64'
{"op":"step","ticks":4}
{"op":"input","kind":"press","action":"$1"}
{"op":"step","ticks":6}
{"op":"export_capsule"}
EOF
}
baseline=$(record_drift right)
buggy=$(record_drift left)
bun game/dev/playtest.mjs --bin "$drift" replay-capsule "$buggy"
bun game/dev/playtest.mjs --bin "$drift" replay-capsule "$buggy" "$baseline"
```

The first replay checks that the wrong turn reproduces. The second compares it
with the baseline:

```json
{"ok":true,"tick":"0","data":{"matched":false,"end_tick":"10","final_hash":"0xc620d3b4d027ba6e","baseline_hash":"0x4a0fa90d8912602f","first_divergence_tick":"4","detail":"component `Transform` of entity 0v0, field `0.translation.x`: -14.7525015 against -15.2525015"}}
```

`matched` is the verdict. A comparison that finds a difference still returns
`"ok":true`. `first_divergence_tick` is the first tick that differs, and
`detail` names the component, the entity and the field, with the baseline's
value first. If only the inputs differ, it names the first changed input
instead. The comparison finds the first difference even when a later turn
brings both runs to the same final hash.

Both runs must come from this build and cover the same ticks. A capsule too
large for one request line can go to
`PlaytestSession::compare_capsule_bytes(&baseline, &candidate)` in a test.

## Turn a session into pictures

Add `{"op":"export_save"}` at each moment you want to see and keep the replies
in a file. From the game's directory, draw each save:

```sh
./game inspect --playtest replies.jsonl
```

`inspect` loads each save in the native host, checks its hash and writes a
picture under `target/inspect/`.

## Drive a page in the browser

`--url` sends requests to a game open in a browser. For games that keep look
settings in files, the server that tunes those files also passes requests to
the page. From the root of the engine checkout, start the server for Plant
Life's Contract HUD.

```sh
bun game/dev/serve.mjs --game plant-life-contract-web
```

It prints the page's address, then the address of its tuning panel. Open the
game page in one tab. In a second terminal at the root of the checkout, set
`token` to the part of the panel's address after `#`. Pause the game and
advance 60 ticks.

```sh
bun game/dev/playtest.mjs --url http://127.0.0.1:8000 --token "$token" pause
bun game/dev/playtest.mjs --url http://127.0.0.1:8000 --token "$token" step 60
```

The server that `./game dev` starts does not answer these requests.

Live checkpoints use the page's `save` and `load`. Plant Life accounts for
time away from the garden, so restoring a tick can change the world hash.
Use `--bin` to compare runs under the virtual clock.

A live page runs by itself, so hold its clock first with `pause` and let it go
with `resume`. Those two are command-line verbs that work only with `--url` (a
program started with `--bin` is always held); inside `--script` JSONL with
`--url`, send `{"op":"clock","mode":"held"}` or `{"op":"clock","mode":"live"}`
instead.

A live page supports `clock`, `step`, `observe`, `input`, `checkpoint`,
`restore` and `batch`, and refuses other `op`s with `unsupported_in_live_mode`.
Live `observe` ignores `mask` and returns `{ state, checkpoints }`. Live `input`
is limited to `press`, `release`, `tap` and `message` on a
[bridge page](WEB.md#describe-the-hud-to-the-page) (other kinds return
`refused: "page"` with `unsupported_in_live_mode` in `message`), with two
differences from `--bin`:

- `message` takes a JSON `payload` matching the bridge schema, not `payload_hex`.
- `tap` presses, calls `advance(hold_ticks)` immediately (so the clock must
  already be held), and releases.
