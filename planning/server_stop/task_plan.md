# Task plan: a stopped server releases its ports

## Goal
After `StopHandle::stop()`, `cat_rigctl::run_with_native` returns with every
listener closed, so a server started again on the same ports (after a serial
device is unplugged and plugged back in, or the radio is switched off and
on) can bind them.

## Phases
1. [x] Reproduce: a test that starts a server with a console port and a raw
   CAT TCP port, stops it, and binds both ports again.
2. [x] Console listener: `cat_native::serve_until(listener, host, stopped)`,
   a non-blocking accept loop that checks `stopped` every 50 ms; `serve`
   keeps its blocking behaviour.
3. [x] Linux listener tasks: owned by `run_with_native` (boxed futures in
   `select_all`) instead of spawned, so the ones still waiting are dropped,
   and their sockets closed, when it returns.
4. [x] Windows: the console listener uses `serve_until` too.
5. [ ] Not done: the Windows raw TCP/UDP and rigctl listener threads still
   block in `accept`/`recv`; same problem there, needs its own change and a
   Windows test run.
