# Port a mobile app to Exact

Start with one screen of your iOS or Android app. Describe its views, state and requests in Contract. Keep short calculations in a `derive` and move longer functions to TypeScript. For an app written for Exact 2, follow [Moving from Exact 2](migrate.md).

## Before you start

[Create an app](start.md#create-an-app) and check which features work on the hosts you need.

- **Hosts.** Run `exact check ios` and `exact check android` on each screen as you write it. A control can pass on one and be refused on the other. See [Which control each host draws](controls.md#which-control-each-host-draws).
- **Device features.** Look up each camera, notification or sign-in call in [Where packages run](../../@main/modules/PACKAGES.md#where-packages-run). Several standard packages declare operations that no native host runs yet.
- **Stored records.** Android has no local collections, and iOS keeps them only for a signed-in account. See [Keep data on the device](data.md).

After the list works, open a detail screen from a row and save one edit. That exercises navigation and writes before you move the rest of the app.

## Find the matching feature

### Screens and state

| You have | Use in Exact |
| --- | --- |
| A function component, a `View` or a composable | A [`component`](contract.md#components-providers-and-slots) with typed `props` |
| `useState`, `@State` or `remember` | [`state`](contract.md#state-derives-and-actions) |
| `useMemo` or a computed property | `derive` |
| An event handler or a view model method | `action` |
| Context, `@Environment` or `CompositionLocal` | [`provide` and `inject`](contract.md#provide-and-inject) |
| A fetch when a screen appears | A [`source` and a `resource`](contract.md#resources-and-mutations) |
| A save, with a loading state | A [`mutation`](contract.md#send-a-mutation) sent from an action |
| `setInterval`, `Timer` or a delayed coroutine | A [`task`](contract.md#timers) with `every` or `after` |
| `Platform.OS` | [`exactPage()`](../../@main/modules/BUILTINS.md) reports `platform` at runtime. Both branches must pass the host's checks. |
| `Dimensions` or a size class | `exactViewport()`, which reports `width`, `height` and the safe area |

### Views and controls

| You have | Use in Exact |
| --- | --- |
| `View`, `VStack`, `Column` | `column` |
| `HStack`, `Row` or `flexDirection: 'row'` | `row` |
| `ZStack` or `Box` | `box` with `position="relative"` and children with `position="absolute"` |
| `ScrollView` | `scroll` with a limited height, or `flex=1 min-height=0` |
| `FlatList`, `UITableView`, `RecyclerView`, `LazyColumn` | [`list virtualized=true`](interactions.md#long-and-grouped-lists) |
| A grouped settings screen | `list listStyle="inset-grouped"` with a `section` for each group |
| `Pressable`, `Button` | `button` with `press` |
| `TextInput`, `TextField`, `EditText` | `input` with `value` and `input` |
| `Switch`, `Toggle` | `input type="checkbox" switch` on iOS. Android accepts it but doesn't draw it yet. |
| `Image`, `AsyncImage` | `image` with `alt` and a size |
| SF Symbols or Material icons | [`image "symbol:add"`](styles.md#icons-and-symbols) |
| `Alert` | `dialog role="alertdialog"` |
| A sheet | A route with `navigationPresentation="modal"` |
| A pull-down menu | `column popover="auto" role="menu"`, opened by a [button's `popovertarget`](interactions.md#dialogs-menus-and-sheets) |
| A long-press menu | The same menu, named by [`contextPopover`](interactions.md#dialogs-menus-and-sheets) with a `contextmenu` action (on routed `link` elements on iOS) |

### Navigation, motion and storage

| You have | Use in Exact |
| --- | --- |
| A stack navigator, `NavigationStack` or `NavHost` | [`routes`](contract.md#routes-and-overlays), with `push` and `back` |
| A tab navigator, `TabView` or bottom navigation | [`tab` routes](../../@main/contract/reference/docs/recipes/tabs.md) |
| A deep link | The route's path, such as `/note/:id` |
| `StyleSheet`, view modifiers or a theme | [`style` blocks](styles.md#reusable-styles) and [Forma tokens](forma.md) |
| `Animated`, `withAnimation` or `animate*AsState` | [`transition`](motion.md#animate-a-change-with-transition), springs and `keyframes` |
| A pan or a pinch | [Gestures](motion.md#gestures) and [drag handles](motion.md#drag-handles) |
| `AsyncStorage`, `UserDefaults` or `DataStore` | [`state … persist`](data.md#save-a-small-value) |
| SQLite, Core Data or Room | [Collections](data.md#keep-records-in-a-collection), where the host supports them |
| A native module or a platform channel | An [app-owned module](../../@main/modules/AUTHORING.md) |

## Move one screen

This screen loads a list of tasks and can hide the ones that are done. Each task has a string ID, a title and a boolean `done` flag.

```tsx
export function Tasks() {
  const [tasks, setTasks] = useState<Task[]>([]);
  const [showDone, setShowDone] = useState(true);
  useEffect(() => {
    fetch('https://api.example.com/tasks')
      .then(r => r.json())
      .then(setTasks);
  }, []);
  const visible = tasks.filter(t => showDone || !t.done);
  return (
    <View style={{ flex: 1, padding: 16, gap: 12 }}>
      <Text style={{ fontSize: 28 }}>Tasks</Text>
      <Button title="Show or hide done" onPress={() => setShowDone(!showDone)} />
      <FlatList
        data={visible}
        keyExtractor={t => t.id}
        renderItem={({ item }) => <Text>{item.title}</Text>}
      />
    </View>
  );
}
```

In `app.contract`, declare the request as a `source` and the filter as a `derive`. The screen shows a loading message while the request is pending and offers a retry if it fails.

```contract
type Task = {
  id: string,
  title: string,
  done: bool,
}

source loadTasks() -> Task[500]:
  url "https://api.example.com/tasks"

component Tasks:
  state showDone = true
  resource tasks = loadTasks() else empty()
  derive visible = tasks.filter(t => showDone || !t.done)
  action toggleDone:
    showDone = !showDone
  action reload:
    retry tasks
  view:
    column width="100%" height="100%" padding=16 gap=12 box-sizing="border-box":
      text "Tasks" role="heading" aria-level=1
      button "Show or hide done" press=toggleDone testId="toggle"
      if pending(tasks):
        text "Loading" role="status"
      elif failed(tasks):
        button "Try again" press=reload testId="retry"
      list virtualized=true flex=1 min-height=0 estimated-item-height=44:
        for t in visible key=t.id:
          row min-height=44 align-items="center":
            text t.title testId=`task-${t.id}`
```

- There is no effect to write. A resource loads when its component appears and again when an argument changes, so `loadTasks(filter)` would follow `filter`.
- `Task[500]` gives the list a maximum length, so the compiler can check how much work the filter does.
- `key=t.id` keeps a row's state with its record. Don't use the row's position.
- `width="100%" height="100%"` on the root makes room for the list, which needs a limited height to scroll.

Use the `testId` values in `app.test.contract` to check the port with `exact test`. This test loses the first request, answers the retry and checks that filtering makes no further requests.

```contract-test
test "Retry and hide completed tasks":
  before data
  fail fetch "https://api.example.com/tasks" times 1
  expect tree has "retry"
  answer fetch "https://api.example.com/tasks" with 200 [{"id":"a","title":"Read","done":false},{"id":"b","title":"Write","done":true}]
  tap "retry"
  clock data
  expect text "task-b" == "Write"
  tap "toggle"
  expect tree missing "task-b"
  expect text "task-a" == "Read"
  expect fetch "https://api.example.com/tasks" times == 2
```

## Check the screen's behavior

- **State changes when the action ends.** An action reads the values from before it ran, and the compiler refuses a read after a write. Name a new value with `let` and use the name. See [Actions read the state before the action](contract.md#actions-read-the-state-before-the-action).
- **`box` isn't a flex container.** Children of a `box` follow CSS block layout. Use `column` or `row` where you relied on `flex`.
- **Padding adds to `width="100%"`.** Add `box-sizing="border-box"`. Numbers are CSS pixels, which match points on iOS and density-independent pixels on Android.
- **A press needs a control.** `press` on a `box` or `row` is refused. Put the content in a `button`, or in a `link` when it opens a screen.
- **Every control needs a name.** A button that holds only an icon needs an `aria-label`, or the app doesn't compile.
- **A screen is a route.** Switching screens with a state variable works, but it has no Back button, no edge swipe and no URL.

## Move your logic

Keep short calculations in a `derive`. Move parsing, formatting and validation to [`app.ts`](typescript.md), where each exported function takes its input as arguments and returns a value. On iOS, Android, macOS, Linux and in `exact test`, the ibex engine runs it.

Check these limits as you move each function.

- **No request in a function.** `fetch` and `setTimeout` aren't available as globals in an ordinary source. Declare the request as a Contract `source` and pass the reply to your function.
- **No state between calls.** The web refuses a top-level `let`. Keep the value in Contract state, or see [Share TypeScript state across calls](typescript.md#share-typescript-state-across-calls) for Apple hosts.
- **Not every package loads.** The web refuses imports from `node_modules`. Copy the function you need into a file beside `app.ts`. ibex has no `Intl`, so format dates and numbers with [Contract's functions](contract.md#the-date).

[What a function can use](typescript.md#what-a-function-can-use) lists the globals on each host.

## Move your data

- **Settings and drafts.** Use `persist` on the root component's state. Declaring the state doesn't import a value that your current app stored under another key.
- **Records.** Choose a collection, your server or an app-owned module for each table, after checking the hosts. Decide how existing rows move before you replace an installed app.
- **Secrets.** Keep a token out of `persist`. See [Sign-in and secrets](sign-in.md).

To update an app that is already in a store, set `host.ios.bundleId` and `host.android.applicationId` in `app.json` to its registered identifiers. Test the update on a copy of real data first.

## Check the port

1. Run `exact check` for each host you ship.
2. Write one [test](testing.md) for each thing a person can do on the screen, including a failed request.
3. Open each screen on a device or a Simulator beside the old app. Compare long titles, large text, the keyboard and dark mode.
4. If a screen builds but looks or acts wrong, find what you see in [Pitfalls](pitfalls.md).
