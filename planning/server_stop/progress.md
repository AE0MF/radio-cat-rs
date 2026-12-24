# Progress

- Test written and seen failing (console and raw ports still bound).
- `serve_until` added and used for the console listener on Linux and
  Windows; Linux listener futures owned by `run_with_native`.
- `cargo test -p cat-native -p cat-rigctl` passes; clippy clean; rustfmt
  applied to the changed lines only (the base was already clean).
- Windows build not checked yet (no Windows machine in this run).
