# Web emitter

`exact-static-web` compiles Contract into the static site that
`exact --static-web build APP --out DIRECTORY` publishes.

- The [web emitter reference](REFERENCE.md) describes what a build publishes
  and lists its refusals. It is published at
  [exact.expo.dev/docs/reference/web](https://exact.expo.dev/docs/reference/web).
- The [website guide](AUTHORING.md) builds an app with the installed `exact`
  tool.
- [Web emitter internals](INTERNALS.md) records how the emitter is built and
  checked.

Run the reference's examples through Cargo from this checkout:

```sh
cargo run -p exact-cli --bin exact -- --static-web build apps/hello --out target/site/hello --dev --json
cargo run -p exact-cli --bin exact -- --static-web build apps/web-fixture/counter --out target/site/counter --json
cargo run -p exact-cli --bin exact -- --static-web build apps/hello --out target/site/left --fragment left --json
```
