# Agent resources

Use these instructions for a checkout of [expo/exact](https://github.com/expo/exact) on `main`. For an older project, use the [Exact 2 index](https://exact.expo.dev/docs/exact2/llms.txt).

## Start prompt

```prompt Start with Exact
{{START_PROMPT}}

Build the Hello example in a new directory. Open the generated page and verify that it displays Hello world. Tell me which file to edit and how to rebuild it.
```

To build something of your own, copy the prompt for [an app](start.md) or [a website](../../@main/web/AUTHORING.md). Both have the agent check, test and verify its work.

## Choose where code goes

Write each part of an app in the first layer that can express it:

1. **Contract** (`app.contract`): views, state, actions, routes, types, HTTP sources, local collections and tests.
2. **TypeScript** (`app.ts`): logic that Contract cannot express, as one named export for each source. It runs on `ibex3` on iOS, Android, macOS and Linux, and as a browser module on the web. See [Call TypeScript from Contract](typescript.md).
3. **Rust**: deterministic games and simulations, codecs, and work that needs a Rust crate. See [Write a game](../../@main/game/GUIDE.md) and [Answer data requests in Rust](rust-data.md).
4. **A module**: a platform API that no layer above reaches. List an `@exact/*` package or your own `local/<name>` module under `packages` in `app.json`, with the `grants` it needs. See [Build an app-owned module](../../@main/modules/AUTHORING.md).

## Look up the language

`contract vocab` prints the [Contract lookup card](../../@main/contract/reference/CARD.md) with functions, tags, parts, common test steps, session commands and short how-tos. The [authored test reference](../../@main/contract/reference/docs/contract-grammar.md#authored-tests) lists every step and the commands that run it. Run `contract vocab <name>` for one function, tag, style or recipe, and `contract vocab --all` for every table. From the checkout, run it as `cargo run --locked -p contract -- vocab`.

## Drive the app

`exact open` starts a session for the `app.contract` in the current directory and keeps it under `.exact/`. Every later command reaches the same session. Name a host (`web` or `ios`) before the target to drive that host, or none for the session's own engine. With [the testing guide's counter](testing.md#write-a-test):

```sh
exact open /
exact press increment
exact show count
exact checkpoint
exact why count
exact close
```

- **Act:** [`press`](../../@main/cli/REFERENCE.md#press), [`type`](../../@main/cli/REFERENCE.md#type), [`back`](../../@main/cli/REFERENCE.md#back), [`scroll`](../../@main/cli/REFERENCE.md#scroll) and [`clock`](../../@main/cli/REFERENCE.md#clock) move the app forward and report the requests each turn released.
- **Read:** [`show`](../../@main/cli/REFERENCE.md#show) prints the screen's or a node's text, [`style`](../../@main/cli/REFERENCE.md#style) a style value, and [`wait`](../../@main/cli/REFERENCE.md#wait) blocks until a node shows a text or a state holds.
- **Answer the network:** [`requests`](../../@main/cli/REFERENCE.md#requests) lists the requests the app is waiting on, and [`answer`](../../@main/cli/REFERENCE.md#answer) replies to one with a body file or a failure.
- **Explain:** [`why`](../../@main/cli/REFERENCE.md#why) names the turn and source line that set a state, node, request or style. [`record`](../../@main/cli/REFERENCE.md#record) prints what turns did, and [`inspect`](../../@main/cli/REFERENCE.md#inspect), [`provenance`](../../@main/cli/REFERENCE.md#provenance) and [`lookup`](../../@main/cli/REFERENCE.md#lookup) map nodes to source.
- **Return to a checkpoint:** [`checkpoint`](../../@main/cli/REFERENCE.md#checkpoint) prints where the session stands, and [`reopen`](../../@main/cli/REFERENCE.md#reopen) replays a fresh engine to an earlier checkpoint.

A session keeps the app it compiled at its first `open`. After you edit the source, run `exact close` and open it again.

## Test and verify

Write tests in `app.test.contract` and run them with `exact test`. `exact verify` walks the app's screens, URLs and requests on its own. See [Test and verify an app](testing.md).

Before you report a change as done, `exact check` reports no errors, `exact test` reports 0 failed, and `exact verify` reports `verified (hostless)` or every unknown claim is explained. Then run the app on each host it ships to. `exact dev` serves it on the web, iOS, macOS and Linux.

If an app builds but looks or acts wrong, find what you see in [Pitfalls](pitfalls.md) or [Game pitfalls](game-pitfalls.md).

## Check Contract over MCP

`exact-agent-mcp` is a local MCP server that type-checks Contract files with the compiler. Build it from the checkout:

```sh
cargo build --locked -p exact-agent-mcp
```

Add a stdio server to your MCP client that runs it on your app's directory:

```json
{
  "command": "/path/to/exact/target/debug/exact-agent-mcp",
  "args": ["dev-preflight", "/path/to/my-app"]
}
```

It offers three read-only tools:

- `check` type-checks a file in the app's directory (`app.contract` by default) and returns its diagnostics.
- `check_source` type-checks unsaved source at a path, without writing it.
- `list_contract_files` lists the `.contract` files in the directory, 64 by default and at most 128.

It reads no file outside that directory and no source over 16,384 bytes, and a session answers at most 1,024 tool calls.

This server runs on your machine. To search these guides, use the docs site's own server.

## Declare tools in your app

A `tool` describes one of the root component's actions to an agent. You can export these descriptions, but no host offers the actions to a caller yet. `exact check web` checks the declarations. iOS, macOS, Android and Linux refuse them (`table.tools`), so leave them out of an app for those hosts.

```contract
routes nav:
  home "/" render=build

component App:
  state items: string[20] = []
  state lastFailed = false
  tool listItems reads "The shopping list, one item per line." = listItems
    returns items.join("\n")
  tool addItem writes additive closed "Add an item. Fails for an empty name." = addItem
    returns `${items.length} on the list`
    fails when lastFailed
    available when items.length < 20
  tool clearList destroys "Remove every item." = clearList
    available when items.length > 0
  action listItems
  action addItem(name: string, aisle: enum<"produce", "dairy", "other">, quantity: number):
    let refused = name.trim() == ""
    lastFailed = refused
    if !refused:
      items = items.concat([`${quantity} × ${name.trim()} (${aisle})`])
  action clearList:
    items = []
  view:
    main:
      text "Shopping" role="heading" aria-level=1
      for item, i in items key=i:
        text item
```

- After the name, write `reads`, `writes` or `destroys`. Only `writes` takes `additive` (a write that never overwrites). Use `idempotent` if repeating the call changes nothing and `closed` if the tool touches only the app's data.
- `returns` is the answer to the caller. `fails when` is true after the action if it failed. `available when` is false while the tool cannot be called. Write them in this order.

Give each tool a title under `intents.tools` in `app.json`. Here is the complete file for the shopping list.

```json
{
  "name": "Shopping",
  "app": { "id": "com.example.shopping", "name": "Shopping" },
  "intents": {
    "tools": {
      "listItems": { "title": "List Items" },
      "addItem": {
        "title": "Add Item",
        "parameters": {
          "name": { "title": "Name", "description": "The item to buy." },
          "aisle": { "title": "Aisle" },
          "quantity": { "title": "Quantity", "type": "integer" }
        }
      },
      "clearList": { "title": "Clear List" }
    }
  }
}
```

The `doors` list on each entry selects which exports include that tool. It defaults to `["apple", "android", "web"]` for `reads` and `writes`. A `destroys` tool can use only `["apple"]`. A tool with no entry has no doors.

### Export the tool list

`exact-agent-mcp manifest <app-dir>` prints the routes, query parameters (`query_params`), shapes and `tools` the app declares, as JSON. Add `--projection <name>` for the form one kind of caller takes:

```sh
exact-agent-mcp manifest /path/to/my-app --projection webmcp
```

| Projection | What it prints |
| --- | --- |
| `manifest` | Everything the app declares. This is the default. |
| `public` | The routes, query parameters, tools with the `web` door and shapes those tools use. It leaves out `destroys` tools. |
| `webmcp` | The same tools as a list. The `tool` field of each entry has its [WebMCP](https://webmachinelearning.github.io/webmcp/) name, description and input schema. |
| `apple` | The tools with the `apple` door. |
| `android` | The tools with the `android` door. It leaves out `destroys` tools. |
| `mcp` | The five tools and three resources of an [operations server](#serve-operations-from-a-rust-program), and counts of what the app declares. |

To publish the `public` form with a site, add `--agent-manifest` to its build. It writes `.well-known/exact-agent.json` beside the pages:

```sh
exact --static-web build . --out dist --agent-manifest
```

### Serve operations from a Rust program

`McpSession` in the `exact-agent-mcp` crate is an MCP server that you build into your own Rust program. It runs operations and queries you register in Rust. It does not run the Contract actions listed in the manifest. An agent can try a write, see what would change and then ask to commit it. The crate is unpublished, so use a path dependency on `agent/mcp` in the checkout.

Implement `OperationHost` for your data:

| Method | What it does |
| --- | --- |
| `snapshot` | Returns a read-only view of the data. |
| `approve` | Asks a person to accept a change, given the values before and after. Return `Err` to refuse. |
| `commit` | Applies the accepted change in one step. |
| `query` | Runs one of your declared reads. |

Create the session with `McpSession::new(manifest, policy, delegate_id, host)`, add each write with `register_operation` and each read with `register_query`, then call `session.serve_stdio(std::io::stdin().lock(), std::io::stdout().lock())`. See the [in-memory host and session](https://github.com/expo/exact/blob/main/agent/mcp/tests/mcp.rs) for a working example.

The policy limits which collections an operation can use and how many rows it can change. It can also require a receipt from `dry_run` before a write. `redact_field` hides a field's value in `dry_run` and `query` results.

The agent sees five tools:

- `describe` lists the operations and queries.
- `probe` tries up to 32 sets of arguments and says which would work.
- `dry_run` shows what one operation would change and returns a receipt.
- `invoke` evaluates the operation and asks `approve` before committing changes.
- `query` reads up to 64 rows at a time.

A session allows 1,024 calls, 64 commits, 256 changed rows and 1,024 changed fields. Change those limits with `set_session_budget`. `audit_log` and `commit_audit_log` return the latest calls and commits to your program, and the agent cannot read them.

## Search these docs

An agent can search the docs without a checkout or a key:

- **MCP:** `https://exact.expo.dev/mcp` is a read-only server with the tools `search_docs`, `get_page_markdown`, `get_page_info`, `get_site_overview` and `list_sections`. To read part of a long page, call `get_page_info` for its headings, then `get_page_markdown` with a heading's `section`. The server card, `https://exact.expo.dev/mcp/server-card`, lists the protocol versions it supports.
- **HTTP:** `https://exact.expo.dev/ask` answers a keyword search with up to 10 matching sections as JSON, in the [NLWeb](https://github.com/nlweb-ai/website/blob/main/NLWEBSPEC.md) format. Every word except English stop words must match, so send keywords rather than long questions.
- **WebMCP:** in a browser that supports `document.modelContext`, each page offers the tools `search_docs`, `get_page_markdown`, `get_page_info`, `get_site_overview`, `list_sections` and `navigate_page`.

```sh
curl -fsSL 'https://exact.expo.dev/ask?query=haptics'
```

The [agent catalog](https://exact.expo.dev/.well-known/ai-catalog.json) lists the server card, `/ask`, the agent guides and the Markdown indexes. `/.well-known/ard.json` serves the same file.

## Markdown pages

Add `.md` to a page URL or request Markdown directly.

```sh
curl -fsSL -H 'Accept: text/markdown' https://exact.expo.dev/docs/start
```

## llms.txt

[The guide index](https://exact.expo.dev/llms.txt) links to the latest Markdown pages. Use it to find a guide by topic.

## sitemap.md

[The sitemap](https://exact.expo.dev/sitemap.md) includes summaries, modification dates and prerequisites.

## Terminal lookups

After [installing the CLI](start.md#install-exact), run `exact help` to list its commands. Use `exact help build` to inspect build options, `exact ops build --json` for schemas and `exact explain` followed by a diagnostic ID to look up an error.

## Feedback

Check `exact feedback status` before recording any notes. Respect the user's settings. Review notes locally with `exact feedback preview` and ask before sending anything. See the [command reference](../../@main/cli/REFERENCE.md#feedback).
