<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: random rolls in an expression

Roll dice many times a second from a seed and a counter, with no TypeScript and no request for each roll.

**Targets** Web, iOS, Android, macOS, Linux

Contract has no built-in random function: a draw comes from a seed passed to a pure function.
To deal or shuffle a list, use a function in `app.ts`
([randomness and a shuffle](random-and-shuffle.md)). Dozens of rolls a second need no source. `roll(seed, k, n)` is a whole number from 0 to `n - 1`, the `k`th
draw of the stream `seed` names. Copy its three `fn`s. They use only integer `*`, `%` and
`floor`, every product below 2^47, then one division, so every host rolls the same. A `sin`
hash would not, because `Math.sin` can differ between engines. The state is a counter, so the
same seed and count roll the same again.

On the web and Linux the seed is new at each launch. On iOS, Android and macOS it is always 0,
so each launch starts from the same roll.

```contract
type Time = {
  seed: number,
}

fn turn(x: number) -> number = (x % 65536) * 32768 + floor(x / 65536)
fn stir(x: number) -> number = turn((x * (16807 + floor(x / 65536))) % 2147483647)
fn roll(seed: number, k: number, n: number) -> number = floor(stir(stir(stir(1 + (stir(stir(1 + seed % 2147483646)) + k) % 2147483646))) * n / 2147483647)

component Dice:
  state rolls = 0
  state rolling = false
  resource time = exactTime() as shape Time
  derive die = 1 + roll(time.seed, rolls, 6)
  task rollAgain when rolling:
    every(50, next)
  action next:
    rolls = rolls + 1
  action toggle:
    rolling = !rolling
  view:
    column align-items="center" gap=16 padding=16:
      text `${die}` font-size="4rem" font-variant-numeric="tabular-nums" testId="die"
      button press=toggle testId="roll":
        text (rolling ? "Stop" : "Roll")
```

```contract-test
test "the die rolls until it is stopped, and the same seed rolls the same":
  expect text "die" == "1"
  tap "roll"
  clock +500
  tap "roll"
  expect state rolls == 10
  expect text "die" == "6"
  clock +500
  expect state rolls == 10
  reload
  expect text "die" == "1"
```

- `stir` is a Lehmer step (modulus 2^31 − 1) whose multiplier depends on the state, then a
  rotation of its 31 bits; both keep 1 … 2^31 − 2 in range. Two stirs scatter the seed and
  three the count, so consecutive counts give unrelated draws.
- A second stream takes a second seed: `roll(time.seed + 1, k, n)`.
- These rolls suit a game's dice, not a secret. For a secret, use a random value from
  [a function in `app.ts`](random-and-shuffle.md).
