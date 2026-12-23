# Exact Conduit measurements

On December 17, 2026 (Pacific time), a client-rendered Conduit app built with Exact [cb6896b](https://github.com/expo/exact/commit/cb6896b0f06dd1d21b8fd8db14120d101a0b1ab8) completed 66 samples and 8 warmups without browser, HTTP or readiness failures. These measurements describe a local run on a shared desktop.

[Raw samples, environment and source hashes](conduit-current.json)

| Metric                                       |        Result |             Range | Samples |
| -------------------------------------------- | ------------: | ----------------: | ------: |
| Home LCP                                     |         76 ms |          64–76 ms |      15 |
| Article LCP                                  |        168 ms |        164–176 ms |      15 |
| Home CLS                                     |      0.066842 | 0.066842–0.066842 |      15 |
| Favourite confirmed update, observed         |       81.5 ms |      80.8–82.5 ms |      15 |
| Open article, observed                       |       82.0 ms |      80.8–98.3 ms |      15 |
| JS heap after ten route transitions, post-GC |      3.698 MB |    3.697–3.698 MB |       5 |
| Response bodies, recompressed with Brotli 11 | 111,983 bytes |                 — |       1 |
| Decoded JavaScript, inline and external      | 515,512 bytes |                 — |       1 |
| HTTP requests, including preflights          |            12 |                 — |       1 |

The first six results are medians. The byte and request counts come from one separate cold home page load. MB means 1,000,000 bytes. JavaScript comprises 491,777 inline bytes and 23,735 external bytes.

## Environment and procedure

Apple M4 Pro, 14 logical CPUs, 48 GiB memory, macOS 26.6.2, Chrome 159.0.8154.108, headless, 1440 × 900 viewport, device scale 1. The run lasted 32 seconds. One-minute system load was 3.88 at the start and 5.33 at the end. The process used application scheduling policy.

The API supplied 20 articles per feed page, 200 total articles, 20 paragraphs per article and 10 comments. GET responses and favourite writes had a 40 ms delay. The browser was signed in as a fixture user. All traffic stayed on loopback, with no CPU or network throttling.

Each trial reset favourite state and used a fresh browser context with its HTTP cache disabled and service workers blocked. Two warmups preceded 15 interleaved trials of each load and interaction. Home readiness required all 20 previews, loaded tags and authenticated navigation. Article readiness required the body and tenth comment. Visible images and fonts had to finish loading.

Largest Contentful Paint (LCP) uses the final browser entry after content readiness and four stable post-render task turns. Its timestamp is unchanged by the observation wait. Cumulative Layout Shift (CLS) uses the maximum unexpected-shift session window, with gaps below one second and duration below five seconds. Both cover only the page load.

Interaction time starts at a trusted pointerdown and ends after the expected content changes and two animation-frame callbacks. Favourite waits for the server-confirmed count to change from 3 to 4. Article navigation waits for the body and comments. These times bound the observed updates. They do not measure compositor presentation or INP.

Each heap trial loads home, then follows five article/home cycles for ten route transitions through the same article. It forces garbage collection before reading the JavaScript isolate heap. It does not measure total browser memory, ten distinct articles or leak growth.

The byte capture recompresses each fetched response body independently with Brotli quality 11, including duplicate responses, and excludes headers. This gives a computed Brotli size. The server sent gzip. Decoded JavaScript includes executable inline scripts and fetched modules and excludes JSON data and import maps. CDP request events include CORS preflights and redirect hops.

## Source and scope

The repository checkout was [69dc90b](https://github.com/expo/exact/commit/69dc90b8e57ea441b170fff56c67d088e5e31e00). Its compiler and runtime sources match [cb6896b](https://github.com/expo/exact/commit/cb6896b0f06dd1d21b8fd8db14120d101a0b1ab8). The intervening changes affect the website.

The Conduit app was recovered from the public [apps/realworld source at a3c3170](https://github.com/expo/exact/tree/a3c3170bc5fadf910d883e1959493c0b7d20b15f/apps/realworld) and ported to that compiler. The port uses canonical Contract syntax, session-scoped app sources, client rendering, active-route mounting and the built-in Markdown reader. Page size changed from 10 to 20. Favourites update after the API response because the retired optimistic overlay hook is unavailable. No compiler or runtime source was changed for this run.

The deterministic API comes from the public, MIT-licensed [Conduit fixture at 00dc2c8](https://api.github.com/repositories/1404560359/contents/benchmarks/realworld/server.mjs?ref=00dc2c8e469f3d62470b1a63a66ff9892eb3fdff), extended with a signed-in fixture user, resettable favourites and a static server for Exact. The app passed browser checks for feed loading, full article content, comments, navigation, favourite updates and pagination. Other write flows were not exercised.

The raw record includes the file hashes for the port, modified fixture and harness. You can recompute the results from the samples. Repeating the browser run requires those files, which are outside this report.

## Independent Linux run on December 23, 2026

[Linux samples](conduit-linux.json) · [Exact 03d4403](https://github.com/expo/exact/commit/03d4403cff8eaf6c33024d1421ef2b563eeec312)

We rebuilt the app from the same public source and API fixture and wrote a new browser harness. The port, fixture user and harness differ from the December 17 run. The two machines also had different workloads. These results cannot isolate the effect of changes to Exact.

The run used headless Chromium 159.0.8154.6 at 1440 × 900 on a shared Linux server with an AMD EPYC 9454 and 96 logical CPUs. The one-minute load average was 134.25 at the start and 129.33 at the end. The API delay was 40 ms. All 66 samples and eight warmups completed without recorded failures.

| Metric | Median | Range | Samples |
| --- | ---: | ---: | ---: |
| Home LCP | 180 ms | 120–240 ms | 15 |
| Article LCP | 352 ms | 248–376 ms | 15 |
| Home CLS | 0 | 0–0.065791 | 15 |
| Favourite confirmed update, observed | 78.4 ms | 73.1–90.2 ms | 15 |
| Open article, observed | 108.2 ms | 80.7–121.7 ms | 15 |
| JS heap after ten route transitions, post-GC | 3.663 MB | 3.663–3.677 MB | 5 |

The largest painted element was the Conduit heading on Home and the article body on Article in all 15 trials. In one separate cold home load, the browser made 12 requests including preflights. The eight response bodies totaled 112,404 bytes after individual Brotli recompression at quality 11. Decoded JavaScript accounted for 453,644 inline bytes and 23,107 external bytes.
