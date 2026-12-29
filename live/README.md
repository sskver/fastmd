# fastmd live

markdown on the left, the html fastmd makes of it on the right, on every key press. it's online at [static.skver.space/fastmd](https://static.skver.space/fastmd/).

```sh
nix develop .#live   # or bring cargo with the wasm32-unknown-unknown target, wasm-opt and node
live/build.sh        # web/fastmd.wasm
live/serve.sh        # http://127.0.0.1:8123
live/test.sh         # the wasm build against the native one
```

- `wasm/` is fastmd behind three exported functions, without wasm-bindgen
- `web/fastmd.js` loads it and is the only file that knows about pointers
- `web/patch.js` replaces only the blocks that changed, so a 2 MB document still keeps up with typing
- `web/` is all there is to host: static files, no requests to other sites

the build has simd on, which every browser has since 2023. the fonts are Merriweather and JetBrains Mono, under the SIL Open Font License (`web/fonts/LICENSE-*`).
