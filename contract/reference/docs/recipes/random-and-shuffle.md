<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: randomness and a shuffle

Shuffle a quiz's questions and answers from a seed, so the same seed always deals the same order.

**Targets** Web, iOS, Android, macOS

`app.ts` refuses `Math.random()`. Pass `exactTime()`'s `seed` after `with` instead. On the web
the seed is a new whole number below 2^32 at each launch. On iOS, Android and macOS it is
always 0, so every launch deals the same order. To vary the order there, pass a seed from
your server. For rolls in the view, see
[random rolls in an expression](random-rolls.md).

Deal each thing from its own stream: the questions' order from the game, and each question's
answers from the game and the round. One stream for both deals every question the same
shuffle, with its right answer in one place all game. Each question lists its right answer
first, and `deal` marks it `correct` before the shuffle.

```contract
type Choice = {
  id: string,
  text: string,
  correct: bool,
}

type Question = {
  text: string,
  choices: Choice[],
}

type Time = {
  seed: number,
}

component Quiz:
  state game = 0
  state round = 0
  resource time = exactTime() as shape Time
  resource q = deal(game, round) with time.seed as shape Question else empty()
  derive order = q.choices.map(c => c.text).join(" ")
  action next:
    round = round + 1
  view:
    list listStyle="inset-grouped" height="100%":
      section:
        header:
          text q.text
        for c in q.choices key=c.id:
          button press=next testId=`choice-${c.id}`:
            text c.text
```

```ts
type Choice = { id: string; text: string; correct: boolean };

function generator(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

function stream(seed: number, keys: number[]): () => number {
  return generator(keys.reduce((mixed, key) => Math.imul(mixed ^ (key + 1), 0x9e3779b1) >>> 0, seed >>> 0));
}

function shuffled<T>(items: T[], next: () => number): T[] {
  return items
    .map(item => ({ at: next(), item }))
    .sort((a, b) => a.at - b.at)
    .map(({ item }) => item);
}

export function deal(game: number, round: number, seed: number): { text: string; choices: Choice[] } {
  const questions = [
    ["Largest planet?", "Jupiter", "Mars", "Venus", "Mercury"],
    ["Capital of France?", "Paris", "Rome", "Madrid", "Berlin"],
  ];
  const [text, ...answers] = shuffled(questions, stream(seed, [game])).at(round % questions.length) ?? [""];
  const choices = answers.map((answer, i) => ({ id: answer, text: answer, correct: i === 0 }));
  return { text, choices: shuffled(choices, stream(seed, [game, round])) };
}
```

```contract-test
test "each question's answers in an order of their own":
  clock data
  expect state order == "Madrid Paris Rome Berlin"
  expect state q.choices.1.correct == true
  tap "choice-Madrid"
  clock data
  expect state order == "Mars Jupiter Venus Mercury"
  expect state q.choices.1.correct == true
  reload
  clock data
  expect state order == "Madrid Paris Rome Berlin"
```

- A source is asked again, so `round + 1` deals again, `game + 1` a new game.
- For a new order at each ask, read random values in the function. On native hosts use
  `crypto.getRandomValues(new Uint32Array(n))`. The web refuses it: use `crypto.randomUUID()`
  there. Both need `export const grants = 'crypto.random'` in `app.ts`. Test what holds for
  any order.
- One pick per launch, on the web: `xs.at(time.seed % xs.length)`.
