# Answer data requests in Rust

A `resource` can get its data from a function you write in Rust. Use Rust when you already have the logic in a crate, or when a calculation is too slow in TypeScript. Otherwise use [`app.ts`](typescript.md), because no form of Rust data runs on every host.

There are two forms, and an app uses one of them:

| | [Fixed answers](#fixed-answers) | [Live queries](#live-queries) |
| --- | --- | --- |
| Rust runs | Once, before you build | Each time the app asks |
| Arguments | Known when you build | Any value, such as a page number |
| Web | Yes | No |
| iOS | Yes, from a clone | No |
| Linux | Yes | Yes |
| macOS and Android | No | No |
| `exact test` | Yes | Yes |

Android and iOS can pass `exact check` for data that nothing answers there, so build and run the app before you rely on it.

Both forms use the `exact-data-seam` and `exact-logic-abi` crates from a clone of the Exact repository. Put the app beside the clone, called `exact/` here. In the app directory, run `cp ../exact/rust-toolchain.toml .` so rustup selects the same compiler for both. Use a separate app directory for each example.

## Fixed answers

Fixed answers suit data that changes only when you publish, such as a catalogue or a list of articles. A tool runs your Rust once and saves the answers. The app ships the answers and none of the Rust: on the web, they are already in the page.

`app.contract` names the function and the type of its answer:

```contract
type Article = {
  id: number,
  title: string,
}

component App:
  resource articles = articles() as shape Article[]
  view:
    main:
      column gap=12 padding=16:
        for article in articles key=article.id:
          text article.title testId=`article-${article.id}`
```

`app.json` names the crate:

```json
{
  "app": { "id": "com.example.reader", "name": "Reader" },
  "rust": { "module": { "package": "reader-data" } }
}
```

The crate goes in `rust/`. This is `rust/Cargo.toml`:

```toml
[workspace]

[package]
name = "reader-data"
version = "0.1.0"
edition = "2021"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
exact-data-seam = { path = "../../exact/data/seam" }
exact-logic-abi = { path = "../../exact/logic/abi" }
```

And `rust/src/lib.rs`:

```rust
use exact_data_seam::{DataError, DataSource, Value};

struct Reader;

const TITLES: [&str; 3] = ["Field notes", "Tides this week", "A quieter harbor"];

impl DataSource for Reader {
    fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
        match source {
            "articles" => Ok(articles()),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

fn articles() -> Value {
    let rows = TITLES
        .iter()
        .enumerate()
        .map(|(i, title)| Value::record(vec![Value::Number((i + 1) as f64), Value::str(title)]))
        .collect();
    let field_names = Value::list(vec![Value::list(vec![Value::str("id"), Value::str("title")])]);
    Value::record(vec![field_names, Value::list(rows)])
}

exact_logic_abi::export!(Reader, Reader, stateless);
```

A record in a `Value` has positions, not names, so its values follow the order of the fields in the Contract type. A fixed answer that contains records also starts with a list of their field names, one list for each record type. The build uses it to check the order.

### Save the answers

Build the tool once, from the root of the clone:

```sh
rustup target add wasm32-unknown-unknown
cargo build --locked -p exact-web-bake
export EXACT_WEB_BAKE="$PWD/target/debug/exact-web-bake"
```

Save this test as `app.test.contract` beside `app.contract` to check the first saved title.

```contract-test
test "a saved article":
  clock settle
  expect text "article-1" == "Field notes"
```

In the app directory, save the answers, run the test and build the site.

```sh
"$EXACT_WEB_BAKE" snapshot . > answers.json && mv answers.json rust/answers.json
exact test
exact --static-web build . --out dist
```

Commit `rust/answers.json`. Run the tool again after you change the crate, its name, or the name, arguments or types of a query. An Exact update can also need fresh answers. A change to the views alone does not. iOS and Linux read the saved file, and stop with `Rust snapshot failed` when it is missing or no longer matches. `exact test` uses the file when there is one, and otherwise runs the crate. The web always runs the crate, so it needs the tool.

### Limits

- The crate is one file, `rust/src/lib.rs`, that uses only the standard library and the two Exact crates. It cannot read a file, the clock or the network.
- Every `resource` that Rust answers needs arguments that are known when you build.
- The app has no `app.ts`: a crate in `rust/` cannot share the app with one.
- A saved file holds up to 1,024 answers and 16 MiB.

## Live queries

Live queries suit data that depends on what the person does. They run in `exact test`, in a session you open with `exact open`, and on Linux.

```contract
type Article = {
  id: number,
  title: string,
}

component App:
  state page = 1
  action next:
    page = page + 1
  resource articles = articles(page) as shape Article[]
  view:
    main:
      column gap=12 padding=16:
        for article in articles key=article.id:
          text article.title testId=`article-${article.id}`
        button "Next page" press=next testId="next"
```

This form has two crates. `data/` holds the code, and `logic/` exports it. Use the same `app.json` as above with `rust.module.package` set to `reader-logic`. Leave out the `rust/` directory.

| File | Contents |
| --- | --- |
| `data/Cargo.toml` | A library named `reader-data` with `exact-data-seam = { path = "../../exact/data/seam" }` as its only dependency |
| `data/src/lib.rs` | The `DataSource` |
| `logic/Cargo.toml` | A `cdylib` named `reader-logic` that depends on `reader-data = { path = "../data" }` and `exact-logic-abi = { path = "../../exact/logic/abi" }` |
| `logic/src/lib.rs` | `exact_logic_abi::export!(reader_data::Reader, reader_data::Reader);` |

`data/src/lib.rs` answers with the plain value, without the field names:

```rust
use exact_data_seam::{DataError, DataSource, Value};

pub struct Reader;

const TITLES: [&str; 5] = [
    "Field notes",
    "Tides this week",
    "A quieter harbor",
    "Reading the wind",
    "Winter moorings",
];
const PAGE: usize = 2;

impl DataSource for Reader {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        match source {
            "articles" => articles(args),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

fn articles(args: &[Value]) -> Result<Value, DataError> {
    let page = match args {
        [page] => page.as_number(),
        _ => None,
    }
    .filter(|n| *n >= 1.0 && n.fract() == 0.0)
    .ok_or_else(|| DataError::BadArguments("expected a page from 1".into()))?;
    let rows = TITLES
        .iter()
        .enumerate()
        .skip((page as usize - 1).saturating_mul(PAGE))
        .take(PAGE)
        .map(|(i, title)| Value::record(vec![Value::Number((i + 1) as f64), Value::str(title)]))
        .collect();
    Ok(Value::list(rows))
}

#[test]
fn past_the_last_page() {
    for page in [4.0, 1e30] {
        assert_eq!(articles(&[Value::Number(page)]).unwrap(), Value::list(vec![]));
    }
}
```

Run `cargo test --manifest-path data/Cargo.toml` from the app directory. Even a very large page number should give an empty list. To check the button and the titles together, save this as `app.test.contract` and run `exact test`.

```contract
test "the next page brings new titles":
  clock settle
  expect text "article-1" == "Field notes"
  tap "next"
  clock settle
  expect text "article-3" == "A quieter harbor"
```

`exact test` compiles the crate first, so the first run is slow. To build for Linux, point both crates at the same Linux SDK, as [Caltrain](caltrain.md#build-for-linux) does.

## What a query can do

- **Exact calls only `query`.** The `DataSource` trait has other methods, and an app's crate gets none of them: no requests, storage or secrets from Exact.
- **A query returns when it is done.** There is no `async` form. A slow one delays the queries after it, and the screen stays responsive.
- **An error becomes the resource's `Failed` case.** Return `DataError::BadArguments` for a wrong argument. Avoid panics in a query.

[Match the cases of a resource](contract.md#resources-and-mutations) shows how a view handles a failure.

macOS answers data in Rust through another interface, a `store.rs` file that `host.macos.store` turns on. Use `app.ts` on a Mac unless you need one.
