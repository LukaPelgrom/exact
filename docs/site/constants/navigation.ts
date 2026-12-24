import { recipePages } from './recipes.ts';

export type NavPage = {
  route: string;
  path: string;
  source: string;
  movedSectionsFrom?: string;
  description?: string;
  split?: boolean;
  sectionDescriptions?: Record<string, string>;
  hidden?: boolean;
  landing?: boolean;
};

export type NavTab = 'home' | 'learn' | 'reference';

export type NavSection = {
  title: string;
  tab: NavTab;
  card?: { title: string; description: string };
  pages: NavPage[];
};

export const sections: NavSection[] = [
  {
    title: 'Home',
    tab: 'home',
    pages: [
      {
        route: 'docs',
        path: '/docs',
        source: 'site/pages/home.md',
        landing: true,
        description: 'Build apps with Exact for the web, iOS and Android. Start with a working example, then add data, interactions and native features.',
      },
      {
        route: 'home',
        path: '/',
        source: 'site/pages/root.md',
        landing: true,
        description: 'Build exactly what you want. Ultra high speed native apps for web, iOS, macOS, Android, Windows, Linux and more. Control every detail. Built for agents.',
      },
    ],
  },
  {
    title: 'Get started',
    tab: 'home',
    pages: [
      {
        route: 'startHere',
        path: '/docs/start',
        source: 'site/pages/start.md',
        description: 'Install the exact command, create an app from Hello and run it on each platform your computer can build for.',
      },
      {
        route: 'startHereSite',
        path: '/docs/start-site',
        source: '@main/web/AUTHORING.md',
        description: 'Create pages, define routes and choose which parts of a website need JavaScript.',
      },
      {
        route: 'migration',
        path: '/docs/migrate',
        source: 'site/pages/migrate.md',
        description: 'Keep an existing app on Exact 2 while you try Exact 3 in a separate checkout.',
      },
      {
        route: 'porting',
        path: '/docs/learn/porting-from-mobile',
        source: 'site/pages/porting.md',
        description: 'Match iOS and Android features to Contract, then move a task list and test how it handles a failed request.',
      },
    ],
  },
  {
    title: 'Core',
    tab: 'learn',
    pages: [
      {
        route: 'contractForHumans',
        path: '/docs/learn/contract-for-humans',
        source: 'site/pages/contract.md',
        split: true,
        description: 'Learn Contract, the language of an Exact app, from a first component to routes, data, timers and translated text.',
        sectionDescriptions: {
          'your-first-component': 'Read a counter with one state, one action and a view, then build it, serve it and check a file with the compiler.',
          'files-indentation-and-literals': 'How a Contract file is laid out: blocks and indentation, comments, the two spellings of an element, literal values and imports.',
          'values-and-types': 'Declare and update records, carry values in enum cases, choose a fallback for a missing value and bound the length of a list.',
          'expressions-and-functions': 'Operators, match as an expression, pure functions declared with fn, and the list and string methods with their web names.',
          'state-derives-and-actions': 'Why an action reads the state from before it ran, how let and nested actions work, which settings persist, and the evaluation limits.',
          'views-and-repeated-content': 'Conditions, keyed loops and empty blocks in a view, the values an event passes to an action, named styles, and virtualized lists.',
          'components-providers-and-slots': 'Child components with typed props and action props, per-row state, values passed down with provide and inject, and layouts with slot.',
          'routes-and-overlays': 'Declare screens with routes, draw them with outlet, move with push, back and go, redirect old paths, and open sheets, alerts and menus.',
          'resources-and-mutations': 'Declare HTTP sources, match the Ok, Pending and Failed cases of a resource, send mutations, and read build-time data and collections.',
          'time-and-localization': 'Run timers, read the date with exactTime, format dates and numbers, and check translations with the compiler.',
        },
      },
      {
        route: 'typescript',
        path: '/docs/learn/typescript',
        source: 'site/pages/typescript.md',
        description: 'Export TypeScript functions to Contract, return failures with codes and see what ibex allows.',
      },
      {
        route: 'forma',
        path: '/docs/learn/forma',
        source: 'site/pages/forma.md',
        description: 'Name colours, lengths and app modes in app.forma, check them on each host and edit them while the app runs.',
      },
      {
        route: 'styles',
        path: '/docs/learn/styles',
        source: 'site/pages/styles.md',
        description: 'Reuse styles, style states and parts, bundle fonts, draw symbols and lay out around safe areas and folds.',
      },
      {
        route: 'motion',
        path: '/docs/learn/motion',
        source: 'site/pages/motion.md',
        description: 'Animate changes with transitions and keyframes, respect reduced motion, and add drag, swipe and photo gestures.',
      },
      {
        route: 'studio',
        path: '/docs/learn/studio',
        source: 'site/pages/studio.md',
        description: 'Declare app states in a scenarios file, open them side by side and change a design token on all of them.',
      },
      {
        route: 'data',
        path: '/docs/learn/data',
        source: 'site/pages/data.md',
        description: 'Save settings across launches, keep records in a collection and see which hosts store them.',
      },
      {
        route: 'webData',
        path: '/docs/learn/data-on-the-web',
        movedSectionsFrom: '/docs/learn/data',
        source: '@main/web/DATA.md',
        description: 'Connect a page to files, TypeScript, collections and network requests.',
      },
      {
        route: 'rustData',
        path: '/docs/learn/rust-data',
        source: 'site/pages/rust-data.md',
        description: 'Answer a resource from a Rust crate, with answers saved before the build or a live query on Linux.',
      },
      {
        route: 'serverDrivenUi',
        path: '/docs/learn/server-driven-ui',
        source: 'site/pages/server-driven-ui.md',
        description: 'Send a screen from a Rust server to a web page, handle its buttons and place your own components in it.',
      },
      {
        route: 'signIn',
        path: '/docs/learn/sign-in',
        source: 'site/pages/sign-in.md',
        description: 'Sign in with OAuth on iOS or a cookie session on the web, and send a token with a request.',
      },
      {
        route: 'interactions',
        path: '/docs/learn/interactions',
        source: 'site/pages/interactions.md',
        description: 'Handle forms, focus, keys, dialogs, menus, scrolling, lists, drags and gestures on each host.',
      },
      {
        route: 'webInteractions',
        path: '/docs/learn/browser-interactions',
        movedSectionsFrom: '/docs/learn/interactions',
        source: '@main/web/INTERACTIONS.md',
        description: 'Build interactive controls with events, state and browser navigation.',
      },
      {
        route: 'navigation',
        path: '/docs/learn/navigation',
        source: 'site/pages/navigation.md',
        description: 'Add native bars, tabs, sheets and a list beside its detail screen, and see what each host draws for them.',
      },
      {
        route: 'windows',
        path: '/docs/learn/windows',
        source: 'site/pages/windows.md',
        description: 'Open a route in a second window, choose which window comes forward and give a Mac app a Settings window.',
      },
      {
        route: 'geometry',
        path: '/docs/learn/geometry',
        source: 'site/pages/geometry.md',
        description: 'Read the position and size of an element in an action, and scroll, place a panel or show a toolbar from it.',
      },
      {
        route: 'accessibility',
        path: '/docs/learn/accessibility',
        source: 'site/pages/accessibility.md',
        description: 'Name controls, group rows, announce results and adapt to a reader who uses VoiceOver, TalkBack or Orca.',
      },
      {
        route: 'iosHaptics',
        path: '/docs/learn/ios-haptics',
        source: 'site/pages/ios-haptics.md',
        description: 'Bind iOS haptic cues to custom AHAP files in app.json, validate patterns with exact check ios, and fall back cleanly to UIKit.',
      },
      {
        route: 'accessHatches',
        path: '/docs/learn/access-hatches',
        source: 'site/pages/access-hatches.md',
        description: 'Hand the UIKit view of one element to your Swift code to set a property that Contract has no attribute for.',
      },
      {
        route: 'testing',
        path: '/docs/learn/testing',
        source: 'site/pages/testing.md',
        description: 'Write Contract tests, run them without a device, and use exact verify to explore screens and requests.',
      },
    ],
  },
  {
    title: 'Platforms',
    tab: 'learn',
    pages: [
      {
        route: 'platforms',
        path: '/docs/platforms',
        source: 'site/pages/platforms/index.md',
        description: 'Compare the platforms Exact builds for, what each one needs and what waits until after the beta.',
      },
      {
        route: 'platformIos',
        path: '/docs/platforms/ios',
        source: 'site/pages/platforms/ios.md',
        description: 'Run an app in the iOS Simulator with live reload, and set its bundle identity and oldest iOS version.',
      },
      {
        route: 'platformAndroid',
        path: '/docs/platforms/android',
        source: 'site/pages/platforms/android.md',
        description: 'Build an Android APK, install it on an emulator or phone and see what Android shows today.',
      },
      {
        route: 'platformMacos',
        path: '/docs/platforms/macos',
        source: 'site/pages/platforms/macos.md',
        description: 'Run a native macOS app while you edit, then build it, sign it and notarize it for sharing.',
      },
      {
        route: 'platformLinux',
        path: '/docs/platforms/linux',
        source: 'site/pages/platforms/linux.md',
        description: 'Check an app against the Linux alpha, then run it in a GTK 4 window and package it for Debian.',
      },
      {
        route: 'platformWindows',
        path: '/docs/platforms/windows',
        source: 'site/pages/platforms/windows.md',
        description: 'Compile an app to a plan and open it in the Windows preview, a Win32 window drawn by the CPU painter.',
      },
      {
        route: 'platformTerminal',
        path: '/docs/platforms/terminal',
        source: 'site/pages/platforms/terminal.md',
        description: 'Write a view in character cells, run it in a terminal with live reload and build one executable.',
      },
    ],
  },
  {
    title: 'Modules',
    tab: 'learn',
    pages: [
      {
        route: 'packages',
        path: '/docs/packages',
        source: '@main/modules/PACKAGES.md',
        description: 'Add a standard @exact package to an app and call its operations from Contract.',
      },
      {
        route: 'builtins',
        path: '/docs/builtins',
        source: '@main/modules/BUILTINS.md',
        description: 'Read the time and screen size, open links, copy text and keep the screen on without a package.',
      },
      {
        route: 'modules',
        path: '/docs/modules',
        source: '@main/modules/AUTHORING.md',
        description: 'Define an interface in Contract and implement it on each host.',
        split: true,
        sectionDescriptions: {
          'install-a-device-module': 'Add the ready-made camera, contacts, reminders, scanner, speech or storage provider, with the grants and Apple purpose keys each one needs.',
          'port-a-label-scanner': 'Read the text in a label photo on an iPhone, iPad or Mac with the scanner module, and tune recognition for serial numbers or prose.',
          'keep-files-between-launches': "Write durable and cached files from app.ts, separate each account's files on iOS and import the files an Exact 2 app left behind.",
          'send-a-batch-to-supabase-on-android': 'Use a guest login across app launches without passing either Supabase token to TypeScript.',
          'tell-a-refresh-from-a-relaunch': 'Compare a process identifier with a saved marker, so a reload of the app runtime does not look like a crash.',
          'choose-the-public-interface': 'Declare operations, records, events and views in module.contract, share a type between packages and carry 64-bit IDs as strings.',
          'cancel-a-thumbnail-read-when-its-key-changes': 'Key a read by size and URL, so resizing a window retires the old request and its late answer cannot replace the new one.',
          'implement-the-same-member-on-each-host': 'Find the entry file, libraries and resources each host reads, and link an Apple framework or an Android AAR.',
          'pin-swift-dependencies': 'Resolve the remote Swift packages of every module together, and commit the one Package.resolved file that iOS and macOS builds read.',
          'reuse-a-swift-package-result': "Convert a Swift package's own type to the type Exact generates, and keep SQLiteData inside a static framework.",
          'build-for-a-phone': 'Build an unsigned IPA or a test-signed APK for a preview, and sign a development build for your own iPhone.',
          'build-a-widget': 'Give each host a native view with the same props and events, show a hosted page on iOS and fit an HTML note to its pane.',
          'ask-for-access': 'Declare a capability, approve its grant, request permission from a foreground action and record a route on iOS.',
          'open-a-link-in-the-app': 'Give a custom URL scheme a route in app.json, and read the original link when that route opens.',
          'rebuild-after-a-native-edit': 'See which Swift, Kotlin and provider edits can reuse the built host, and which changes need a fresh build.',
          'check-an-update': 'List the packages a later update may select, and compare an updated app with the native release it must run on.',
        },
      },
    ],
  },
  {
    title: 'Games',
    tab: 'learn',
    pages: [
      {
        route: 'game',
        path: '/docs/learn/games',
        source: '@main/game/GUIDE.md',
        description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
        split: true,
        sectionDescriptions: {
          'pinned-bun': "Install the Bun version and the rolldown bundler that the engine's package.json pins, on macOS, Linux or Windows.",
          'a-new-game': 'Create a game outside the engine checkout, check the Metal compiler on a Mac, run its tests and change the pinned engine commit.',
          'the-shape-of-a-game': 'What args, registration, setup, tick and present each receive, and which of them may change saved state.',
          state: 'Register components and resources, query and change entities, and keep a borrow from blocking the next read.',
          'chance-time-and-determinism': 'Draw keyed random rolls from the world seed and tick, and keep clocks, files and threads out of a tick.',
          input: 'Bind keys, buttons, wheels and pointers to actions and axes, save rebindings, and send typed messages from the host.',
          'what-is-seen': 'Declare models, sprites, shapes, text, pictures, screen effects and particles from saved state in present.',
          cameras: 'Set a camera or a follow rig for each view, draw overlays and a screen-space HUD, and film a held run from another angle.',
          'where-things-are': 'Choose a grid cell size, filter by layer, batch spatial queries and reuse scratch buffers without saving them.',
          'movement-and-contact': 'Move a character capsule against colliders, read grounding and hits, and track which triggers began or ended.',
          steering: 'Turn seek, flee, wander, avoid and school behaviours into a velocity and facing that the game applies.',
          'clips-and-tracks': 'Advance animation in saved time when a tick needs its result, and know the order of markers in a crossfade.',
          'what-leaves-a-tick': 'Send durable messages, one-shot cues and sounds that leave only after confirmation, and map sound ids to samples.',
          'saves-checkpoints-and-replays': 'Tell a durable save from a cheap checkpoint, move old saves to a new build and record a replay capsule.',
          'testing-a-game': 'Write a scenario with a start, drives and expectations, then compare native and Wasm runs of the same script.',
          'a-page': "Describe a game's web page in page.mjs, pick its size tier, build it and connect its canvas, sound and refusals.",
          'a-window': 'Open a game in a native window, repeat a scripted run with no window, and write its hash, screenshot, report or save.',
          'when-it-is-slow-or-large': 'Measure draws, animation slots and visited cells, then fix the usual causes: cell size, rewritten looks and allocation.',
          'paged-state-and-tiles': 'Keep large collections in paged vectors and maps that share memory between checkpoints, and draw and collide with tiles.',
          'when-every-entity-moves': 'Write whole runs of rows with for_each_run when nearly every entity changes on each tick.',
          physics: 'Choose the planar or spatial tier, spawn bodies and joints, step the world, read contacts and keep the result deterministic.',
        },
      },
      {
        route: 'gamesSpatial',
        path: '/docs/learn/games-3d',
        source: '@main/game/guide/SPATIAL.md',
        description: 'Build 3D compound bodies, sealed meshes, calibrated lighting and per-view culling in Exact games.',
        split: true,
        sectionDescriptions: {
          'build-a-compound-and-drive-its-load': 'Spawn a moving body from two shapes, hang a weight from it with a distance joint and drop a swept parcel on it.',
          'seal-a-mesh-or-hull': 'Check a triangle mesh and a convex hull, put both in the shape table and give them to a body.',
          'light-a-native-view': 'Register solids and post effects, choose a calibrated light rig such as day or golden hour, and apply a look preset.',
          'cull-static-scenery-per-view': 'Submit only the chunks or instances each camera can see, and find scenery missing from a second camera.',
          'lower-the-world-resolution-and-keep-the-hud-sharp': 'Draw the 3D world at a percentage of the canvas size while the HUD keeps every pixel, for lit and custom producers.',
          'draw-a-ripple-at-a-world-position': 'Write a post effect that turns depth into a world position and expands a ring across the surfaces around an impact.',
          'share-one-mesh-between-near-and-distant-views': 'Keep one vertex buffer and pick a shorter index range for views where small trim is too far away to see.',
          'pack-static-meshes-for-delivery': 'Shrink the baked bytes of rigid models with few distinct vertex positions, and check that every byte comes back.',
          'catch-a-character-walking-in-place': 'Compare the distance the walk cycle covers with the progress along a lane, and fail a test when they drift apart.',
          'layer-a-gesture-over-a-run': 'Play an upper-body clip over a run with its own clock, and trace the clips that move a joint and its parents.',
          'make-a-3d-scene-look-great': 'Turn on soft shadows, ambient occlusion, bloom, lighting rigs and shaped geometry, and pay only for what you enable.',
          'see-which-surfaces-a-post-effect-reaches': "Tint a post effect's mask magenta to see the pixels it selects, and use the surface normal to keep it off walls.",
          'compare-several-shots-from-one-replay': 'Capture shots at several ticks from one simulation with --grouped, and read how each differs from the last.',
          'find-the-closest-pass-in-an-animation': 'Sample a toe and a moving rail through each tick, and fail a test when the gap between them gets too small.',
          'check-a-boot-between-ticks': 'Sample a point on an animated joint at the start, middle and end of a tick, in world coordinates.',
          'draw-a-cable-between-two-animated-characters': 'Follow a hand joint on each of two characters every frame, so both cable ends keep to the arcs the hands make.',
          'trace-both-hands-through-a-swing': 'Sample a few joints at many times between ticks, with each shared parent sampled once, and leave the drawn pose alone.',
          'check-the-delivered-pixels': 'Read colours back from a held native run, test regions of the picture and set up a software adapter on Linux.',
          'ship-a-mac-game': 'Verify the Metal shaders, preview the signed Mac app and package the game as a zip file for local testing.',
        },
      },
      {
        route: 'aseprite',
        path: '/docs/learn/aseprite',
        source: '@main/game/asset-bake/ASEPRITE.md',
        description: 'Import Aseprite sprite sheets, layered outfits, animation timelines and pivot or hitbox channels into a game.',
      },
      {
        route: 'twoFinger',
        path: '/docs/learn/two-finger-input',
        source: '@main/game/guide/TWO-FINGER.md',
        description: 'Let a game world on iOS read two contacts in one view, so one thumb steers while the other jumps.',
      },
      {
        route: 'gamesWeb',
        path: '/docs/learn/games-web',
        source: '@main/game/guide/WEB.md',
        description: 'Publish a game as static files, put its canvas on your page and check the release in Chromium.',
      },
      {
        route: 'gamesPlaytest',
        path: '/docs/learn/games-playtest',
        source: '@main/game/guide/PLAYTEST.md',
        description: 'Drive a game with JSON requests, save checkpoints and find the first tick where two runs differ.',
      },
      {
        route: 'gamesAppkit',
        path: '/docs/learn/games-appkit',
        source: '@main/game/guide/APPKIT.md',
        description: 'Run one or more game sessions inside an NSView of your own Mac app.',
      },
    ],
  },
  {
    title: 'Examples',
    tab: 'learn',
    pages: [
      {
        route: 'notes',
        path: '/docs/examples/notes',
        source: 'site/pages/notes.md',
        description: 'Explore account-specific local storage and offline edits in the Notes app.',
      },
      {
        route: 'stocktake',
        path: '/docs/examples/stocktake',
        source: '@main/apps/stocktake/README.md',
        description: 'Run an inventory app that counts products using a camera or a product code.',
      },
      {
        route: 'shop',
        path: '/docs/examples/shop',
        source: 'site/pages/shop.md',
        description: 'Browse a shop app with collections, search, products and a cart, and answer its requests from files.',
      },
      {
        route: 'sdui',
        path: '/docs/examples/sdui',
        source: 'site/pages/sdui.md',
        description: 'Run the server-driven UI demo: screens and widgets a server streams, and a sandboxed web artifact.',
      },
      {
        route: 'terminalHarness',
        path: '/docs/examples/terminal-harness',
        source: 'site/pages/terminal-harness.md',
        description: 'Run a terminal app that reloads its Contract layout and TypeScript while it keeps its scrollback.',
      },
      {
        route: 'frame',
        path: '/docs/examples/frame',
        source: 'site/pages/frame.md',
        description: 'Run a camera app that copies the color you tap, built on a native view for iOS, Android and Linux.',
      },
      {
        route: 'badge',
        path: '/docs/examples/badge',
        source: 'site/pages/badge.md',
        description: 'Crop an avatar with a native editor, and see how an app wraps a third-party iOS library.',
      },
      {
        route: 'caltrain',
        path: '/docs/examples/caltrain',
        source: 'site/pages/caltrain.md',
        description: 'Explore a train schedule app with Rust data, a widget, a watch screen and Live Activities.',
      },
    ],
  },
  {
    title: 'Recipes',
    tab: 'learn',
    pages: [
      {
        route: 'recipes',
        path: '/docs/recipes',
        source: 'site/pages/recipes.md',
        description: 'Copy an example for a common task, such as a form, a chat thread, a sheet or a timer.',
      },
      ...recipePages,
    ],
  },
  {
    title: 'Delivery',
    tab: 'learn',
    pages: [
      {
        route: 'updates',
        path: '/docs/updates',
        source: '@main/toolchain/guides/app.md',
        description: 'Check an app, inspect a release plan and stage a signed mobile update.',
      },
      {
        route: 'store',
        path: '/docs/store',
        source: '@main/toolchain/guides/store.md',
        description: 'Prepare, sign and export iOS and Android packages for distribution.',
      },
    ],
  },
  {
    title: 'CLI & config',
    tab: 'reference',
    pages: [
      {
        route: 'commands',
        path: '/docs/reference/cli',
        source: '@main/cli/REFERENCE.md',
        description: 'Look up Exact commands, arguments, exit codes and JSON results.',
        split: true,
        sectionDescriptions: {
          'help-and-feedback': 'Print help, the version and the operation table, explain a diagnostic ID, list the designs that govern a path, and send authoring feedback.',
          'set-up-and-develop': 'Check host prerequisites, move the toolchain pin, serve an app with live reload, create native modules and print the Exact 2 migration checklist.',
          'check-format-and-fix': 'Check Contract files and host admission, format a Contract file, and apply the machine-applicable fixes from diagnostic records.',
          'drive-a-session': "Open a URL in the app's session, press, type, go back, scroll, advance the clock, wait for a condition, read screen text and close the session.",
          'inspect-and-edit': 'Select a node, trace it to its source, read its styles and tokens, set a Forma token or a style literal, and undo the last source edit.',
          'requests-records-and-checkpoints': "List and answer the app's outstanding requests, read what turns did and why, read or reopen a checkpoint, and list leases and long-running work.",
          'studio-scenarios': 'Declare Studio scenarios, make them live, send them input and token edits, refresh stale previews and read the board as JSON.',
          'test-and-verify': "Run authored Contract tests in fresh hostless sessions, and check an app's hostless facts to print a receipt.",
          'build-and-release': 'Build for the web, Mac or Linux, export mobile packages, inspect, sign or stage a mobile release, publish updates and resolve fault records.',
        },
      },
      {
        route: 'diagnostics',
        path: '/docs/reference/diagnostics',
        source: '@main/diag/REFERENCE.md',
        description: 'Find an error by its diagnostic ID and compare failing and corrected examples.',
        split: true,
        sectionDescriptions: {
          'command-line': 'Refusals from the command parser, output and internal errors, and the IDs that explain, governs and feedback report, each with a failing command and its fix.',
          compiler: 'Contract compiler findings: a read after an assignment, controls with no accessible name, press on a non-control, list-step limits and inherited Forma dials.',
          'checks-and-fixes': 'What check, fmt, fix and verify report: compiler errors and warnings, unformatted files, fixes that cannot apply and facts the app does not hold.',
          sessions: 'Refusals from a running session: no app or session, a missing test ID or selection, a stale or refused edit, a missed wait and checkpoint replays.',
          'studio-boards': 'Studio board refusals: an unknown or duplicate scenario, no launcher for its host, the live bound, a selection that does not reproduce and a refused token edit.',
          'development-and-delivery': 'Refusals from dev, build and push: no app to serve, missing build prerequisites, signing or producers, iOS stamping, and OTA updates that cannot publish.',
        },
      },
      {
        route: 'appManifest',
        path: '/docs/reference/app-json',
        source: '@main/contract/reference/APP-JSON.md',
        description: 'Look up every top-level app.json key, the capabilities a module requires and the grant lines a data module declares.',
        split: true,
        sectionDescriptions: {
          'identity-and-install': "Set the app's identity, name, icons, launch colors, appearance and store categories in app.json.",
          'system-integration': 'Declare shortcuts, URL schemes, file types, share targets, widgets, Live Activities and in-app purchases.',
          'packages-and-modules': 'Name the packages and native modules an app links, their settings, hatch words and data attributes.',
          'module-capabilities': 'Grant a module capability such as the camera, the clipboard or push notifications in app.json.',
          'grant-lines': 'Check which grants work in named TypeScript sources and look up the syntax for data module grants.',
          'device-grants': 'Look up the purpose key, iOS usage descriptions and Android permissions for each device grant.',
          'data-build-and-run': 'Configure build settings, string tables, TypeScript and Rust placement, app commands and sign-in.',
          'hosts-and-release': 'Set per-platform host settings, install methods and the update channel, and leave toolchain keys alone.',
          'static-web-build': 'Tune the static web build: route publication, pre-rendered entries, drawers, settings and shortcuts.',
        },
      },
      {
        route: 'security',
        path: '/docs/reference/security',
        source: '@main/security-philosophy.md',
        description: 'Read the threat model, trust boundaries and the security controls that run today, and what is still planned.',
      },
    ],
  },
  {
    title: 'Language & UI',
    tab: 'reference',
    pages: [
      {
        route: 'compilerDiagnostics',
        path: '/docs/reference/compiler-diagnostics',
        source: '@main/contract/reference/DIAGNOSTICS.md',
        description: 'Find a Contract compiler error by its ID and see a program the compiler refuses with it.',
        split: true,
        sectionDescriptions: {
          syntax: 'Parse errors: unquoted values with units, misplaced provide, slot and task forms, duplicate declarations, retired keywords, and expressions nested too deep.',
          types: 'Type errors: unknown names, fields and functions, wrong argument counts and types, persisted slots, task keys, callbacks, and branches that disagree.',
          analysis: 'Analysis errors: an unknown action, handler and action arity, props or routes outside the root, and task gates or sequences that read the clock.',
          routes: 'Route errors: duplicate, shadowed and invalid patterns, a parent parameter a route cannot supply, the first tab root, unknown routes and computed paths.',
          lowering: 'Lowering errors: unknown tags, attributes and classes, attribute values, timers, styles and keyframes, route placement, iframes, tables and resource options.',
          'imports-and-blocks': 'Imports of files that are not Contract or that need their own path, and the bodies of task, sequence and style blocks.',
          'first-frame': 'Errors from baking the first frame: a declared field that exactViewport, exactPage, exactTransport or a MIDI port does not answer.',
        },
      },
      {
        route: 'contractGrammar',
        path: '/docs/reference/contract-grammar',
        source: 'site/pages/contract-grammar.md',
        description: 'Look up the grammar of a Contract file, the rules for each form, and the tags, events and host commands that each host accepts.',
        split: true,
        sectionDescriptions: {
          'lexical-rules': 'How a Contract file is read: indentation and line breaks, comments, names, reserved words, numbers with units, strings, templates and colours.',
          declarations: 'The grammar of each top-level form: use, type, enum, fn, data, source, api, collection, style, keyframes, routes, app, assert and preview.',
          'components-and-actions': 'The grammar of a component: props, events, slots, state, resources, mutations, tasks, sequences, tools and the statements of an action.',
          views: 'The grammar of a view: elements with and without parentheses, component uses, conditions, keyed loops, cases and local style defaults.',
          'expressions-and-types': 'Operator precedence, calls, match, options, record updates, list methods and every type, with the JavaScript forms Contract refuses.',
          'semantic-restrictions': 'Rules the grammar does not show: names, reads and writes in an action, root-only members, web restrictions, and compile and evaluation limits.',
          'built-in-tags': 'Every built-in tag with the hosts that accept it, the HTML names to replace, style parts and states, and the values of position-area.',
          events: 'Every event with its element, the values its action receives, its record and the hosts that accept it, and the fields of each record.',
          'host-commands': 'Every command an action can run, from focus and scrolling to dialogs, files, sharing and updates, with its arguments and hosts.',
        },
      },
      {
        route: 'pitfalls',
        path: '/docs/reference/pitfalls',
        source: 'site/pages/pitfalls.md',
        description: 'Look up an app problem by what you see on screen, from layout and lists to iOS navigation, input and tests.',
        split: true,
        sectionDescriptions: {
          layout: 'Fix titles that push neighbours away, photos that fill a row, hidden text, collapsed widths and scroll areas that never scroll.',
          'lists-and-scrolling': 'Keep state with the right row, scroll to a row that is not drawn yet and find out why the web refuses a list.',
          'native-presentation-and-navigation-ios': 'Fix a missing iOS navigation bar title, overlapping screens, a skipped Cancel action, a box that stays in place instead of a sheet and a refused replace.',
          actions: 'Find out why a press changes nothing, a clock stands still, a child component starts again or the wrong component opens.',
          input: 'Fix a dialog that stays open after Save, Enter that does nothing, late field values and keys that never reach a phone.',
          'drag-handles': 'Fix a photo that does not move, springs back on release, moves with its neighbours or works on only some hosts.',
          'access-hatches': 'Change the UIKit view behind an element from Swift, and fix a hatch that does nothing or that another host refuses.',
          websites: 'Fix static web builds that refuse an if in an action, buttons in a loop, a disabled button or a route with no page.',
          'driving-and-testing': 'Know what a test without a host cannot see, and why a browser case is unknown or a resource stays pending.',
        },
      },
      {
        route: 'contractFunctions',
        path: '/docs/reference/contract-functions',
        source: '@main/contract/reference/docs/contract-grammar.md',
        description: 'Look up standard Contract functions, collection operations and test steps, with examples and the commands that run each test.',
      },
      {
        route: 'controls',
        path: '/docs/reference/controls',
        source: 'site/pages/controls.md',
        description: 'See which native control each host draws for a button, switch, select or slider, and how to name it.',
      },
    ],
  },
  {
    title: 'Web & games',
    tab: 'reference',
    pages: [
      {
        route: 'elements',
        path: '/docs/reference/elements',
        source: '@main/web/ELEMENTS-AND-STYLES.md',
        description: 'Check the elements, attributes and styles the web compiler accepts.',
      },
      {
        route: 'webBuild',
        path: '/docs/reference/web',
        source: '@main/web/REFERENCE.md',
        description: 'Inspect a static build, its output files and the checks the web compiler performs.',
        split: true,
        sectionDescriptions: {
          'height-drags-and-springs': 'Let a reader resize an element by dragging a handle, read the release height and velocity, and settle it with a transition or spring.',
          'build-output': "Order the files of a deployment, read the build report's sizes and hashes, and look up a browser stack frame in private source maps.",
          refusals: 'Look up a web.* diagnostic from the static build and what to change in the app, its manifest or its Rust data source.',
          'lists-and-regions': 'How grouped lists draw separators, how live resource lists load and update by key, and which script an active region ships.',
          'routes-and-urls': 'How the build matches escaped and overlapping paths, renders finite URL states from fixed data and keeps visit history.',
          'elements-and-input': 'How a page resolves ID references, reads text input, moves focus, and prints buttons, data attributes and access hatches.',
          'requests-and-sign-in': 'Set up a cookie session on the web, and see how request bodies print numbers and what a refused reply leaves on the page.',
          viewport: 'The size, pointer, contrast, motion, posture and fold values a page can read, and how the first paint handles a different screen.',
          'lengths-and-paint': 'Bind lengths, calc() slots and grid tracks to state, repeat an SVG pattern, layer box shadows and see the browser defaults.',
        },
      },
      {
        route: 'gameInput',
        path: '/docs/reference/game-input',
        source: '@main/web/GAME-INPUT.md',
        description: 'Handle message queue limits, capacity signals and per-send input acceptance outcomes on web game mounts.',
      },
      {
        route: 'replay',
        path: '/docs/reference/replay',
        source: '@main/game/replay/REPLAY.md',
        description: 'Look up how a game recording is kept, the capsule format and every replay and rollback refusal.',
      },
      {
        route: 'gameEffects',
        path: '/docs/reference/game-effects',
        source: '@main/game/guide/EFFECTS.md',
        description: 'Look up particle settings, their refusals and the payload bytes a 2D game effect sends to the shader.',
      },
      {
        route: 'gameCrates',
        path: '/docs/reference/game-crates',
        source: '@main/game/guide/CRATES.md',
        description: 'Add terrain, sky, scenes, music, foresight, picking or system text to a game, one crate at a time.',
      },
      {
        route: 'gamePitfalls',
        path: '/docs/reference/game-pitfalls',
        source: 'site/pages/game-pitfalls.md',
        description: 'Fix taps that do not fire, repeated dice rolls, replays that differ, old saves with wrong values and games that stay blank on a phone.',
      },
    ],
  },
  {
    title: 'Site',
    tab: 'home',
    pages: [
      {
        route: 'components',
        path: '/dev-components',
        source: 'site/fixtures/components.md',
        hidden: true,
        description: 'Every component the site renders, for its tests.',
      },
    ],
  },

  {
    title: 'For AI agents',
    tab: 'home',
    pages: [
      {
        route: 'agents',
        path: '/docs/agents',
        source: 'site/pages/agents.md',
        description: 'Choose where code goes, drive a running app from the terminal, and check Contract from an MCP client.',
      },
      {
        route: 'contractCard',
        path: '/docs/agents/contract-card',
        source: '@main/contract/reference/CARD.md',
        description: 'Contract functions, tags, parts and common test steps on one page, as contract vocab prints them.',
      },
    ],
  },
];

export const searchSuggestions: { title: string; routes: string[] }[] = [
  { title: 'Get started', routes: ['startHere', 'startHereSite', 'migration', 'porting'] },
  { title: 'Learn', routes: ['contractForHumans', 'packages', 'testing', 'platforms', 'data', 'interactions', 'forma', 'motion', 'modules'] },
  { title: 'Reference', routes: ['commands', 'appManifest', 'contractGrammar', 'pitfalls', 'contractFunctions', 'elements', 'controls', 'webBuild', 'gamePitfalls', 'diagnostics', 'compilerDiagnostics', 'security'] },
  { title: 'For AI agents', routes: ['agents', 'contractCard'] },
];

export const headTitles: Record<string, string> = {
  '/docs/reference/cli': 'Exact command reference',
  '/docs/reference/web/build-output': 'Static web build output',
  '/docs/reference/web/refusals': 'Static web build refusals',
  '/docs/reference/web/viewport': 'Read the viewport on the web',
  '/docs/learn/games/state': 'Game state',
  '/docs/learn/games/input': 'Game input',
  '/docs/learn/games/what-is-seen': 'Draw a game',
  '/docs/learn/games/cameras': 'Game cameras',
  '/docs/learn/games/where-things-are': 'Spatial queries in a game',
  '/docs/learn/games/steering': 'Steer game characters',
  '/docs/learn/games/a-page': 'Build a web page for a game',
  '/docs/learn/games/a-window': 'Run a game in a window',
  '/docs/learn/games/physics': 'Game physics',
};

export const tabs: { id: NavTab; title: string; icon: string }[] = [
  { id: 'home', title: 'Home', icon: 'symbol:icon.home' },
  { id: 'learn', title: 'Learn', icon: 'symbol:icon.book' },
  { id: 'reference', title: 'Reference', icon: 'symbol:icon.file' },
];

// Curated cards for the home page's Explore the docs grid (and its Markdown).
export const homeCards: { route: string; path: string; title: string; description: string; icon: string }[] = [
  {
    route: 'startHere',
    path: '/docs/start',
    title: 'Run your first app',
    description: 'Install the exact command, create an app from Hello and run it on each platform your computer can build for.',
    icon: 'symbol:icon.home',
  },
  {
    route: 'startHereSite',
    path: '/docs/start-site',
    title: 'Build a website',
    description: 'Create pages, define routes and choose which parts of a website need JavaScript.',
    icon: 'symbol:icon.globe',
  },
  {
    route: 'contractForHumans',
    path: '/docs/learn/contract-for-humans',
    title: 'Learn Contract',
    description: 'Learn the language of an Exact app, from a first component to routes, data and timers.',
    icon: 'symbol:icon.book',
  },
  {
    route: 'packages',
    path: '/docs/packages',
    title: 'Standard packages',
    description: 'Add a standard @exact package to an app and call its operations from Contract.',
    icon: 'symbol:icon.package',
  },
  {
    route: 'testing',
    path: '/docs/learn/testing',
    title: 'Test an app',
    description: 'Run Contract tests without a device and check how your app handles failed requests.',
    icon: 'symbol:icon.check',
  },
  {
    route: 'game',
    path: '/docs/learn/games',
    title: 'Write a game',
    description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
    icon: 'symbol:icon.layers',
  },
];

export const agentRows: { title: string; detail: string; anchor: string }[] = [
  { title: 'Start prompt', detail: 'The one file to read first', anchor: 'start-prompt' },
  { title: 'Contract lookup card', detail: 'Functions, tags and common test steps', anchor: 'look-up-the-language' },
  { title: 'Search these docs', detail: 'MCP server, /ask and WebMCP tools', anchor: 'search-these-docs' },
  { title: 'Markdown pages', detail: 'Add .md to any page URL', anchor: 'markdown-pages' },
  { title: 'llms.txt', detail: 'Every page in one index', anchor: 'llmstxt' },
  { title: 'sitemap.md', detail: 'Pages with type and prerequisites', anchor: 'sitemapmd' },
  { title: 'Terminal lookups', detail: 'Command help and diagnostics', anchor: 'terminal-lookups' },
  { title: 'Feedback', detail: 'Record an issue locally', anchor: 'feedback' },
];
