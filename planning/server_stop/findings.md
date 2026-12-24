# Findings

- `cat_native::serve` loops on a blocking `accept()` on its own thread. A
  blocking `accept` can't be interrupted from another thread, so the thread,
  and the listener, live until the process exits.
- `run_with_native` (Linux) spawned each listener as a `monoio` task and
  awaited them with `select_all`. Dropping a `monoio` `JoinHandle` detaches
  the task; it does not cancel it. The listener tasks that had not ended
  kept their sockets after `run_with_native` returned.
- Reproduced by `a_stopped_server_releases_its_ports`: before the change,
  binding the ports after the stop failed with "Address already in use".
- Accepted sockets: on Linux they don't inherit `O_NONBLOCK` from the
  listener, on some other platforms they do; `serve_until` sets each one
  back to blocking explicitly, as `serve_one` expects.
