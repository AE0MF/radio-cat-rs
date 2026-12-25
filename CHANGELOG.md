# Changelog

Changes that other users of these crates may need to act on. There are no
releases yet; everything here is on `main` (or headed there).

## Unreleased

### Changed

- **cat-rigctl: raw keyer text is refused by default** on radios with no
  keyer stop. The raw TCP and UDP CAT listeners answer
  `ERR raw keyer text (KY) is refused ...` to any frame with a `KY`
  command carrying text (`KY;` alone, the buffer query, still passes),
  without sending it to the radio. Set
  `ServerConfig::allow_raw_keyer_text = true` to pass them. Radios whose
  `RigctlRadio` reports `keyer_stop_supported()` are not affected.
- **cat-rigctl: a server's last word on its radio.** When
  `run_with_native` ends, it waits for everything queued, then stops the
  radio's keyer (where `stop_keyer` is supported), sends PTT off, and reads
  the transmit state back about ten times over a second. It logs an error
  if the radio is still transmitting. Stopping a server now takes about a
  second longer.
- **cat-server:** `BrokerWorker::run_until` (Linux and Windows) returns
  the session instead of dropping it.

### Added

- `RigctlRadio::keyer_stop_supported` and `RigctlRadio::stop_keyer`
  (defaults: `false`, unsupported).
- `ServerConfig::allow_raw_keyer_text` (default `false`).
- `cat_rigctl::keyer_text_refusal`, the check the listeners use.
- `cat_server::BrokerHandle::filtered` and `cat_server::SubmitFilter`: a
  handle that refuses frames by their content.
- `CatClient::into_session` and `Broker::into_session`.
