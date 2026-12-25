# Changelog

Changes that other users of these crates may need to act on. There are no
releases yet; everything here is on `main` (or headed there).

## Unreleased

### Changed

- **cat-rigctl: raw keyer text is refused by default** on text-protocol
  radios (ASCII `;`-terminated CAT) with no keyer stop. The raw TCP and UDP
  CAT listeners answer `ERR raw keyer text (KY) is refused ...` to any
  frame with a `KY` command carrying text (`KY;` alone, the buffer query,
  still passes), and `ERR raw frame refused: control byte ...` to any frame
  holding a control byte other than CR or LF, without sending either to the
  radio. Set `ServerConfig::allow_raw_keyer_text = true` to pass them.
  Radios whose `RigctlRadio` reports `keyer_stop_supported()`, and
  binary-protocol radios such as CI-V, are not affected.
- **cat-rigctl: a server's last word on its radio.** When
  `run_with_native` ends, it waits for everything queued, then stops the
  radio's keyer (where `stop_keyer` is supported), sends PTT off, and reads
  the transmit state back up to ten times over about a second. If a read
  says the radio is still transmitting, it sends PTT off again and logs an
  error; two unreadable reads in a row end it with an error (state
  unknown). Stopping a server takes about a second longer on a radio that
  answers. On one that has stopped answering, each request waits for the
  broker's request timeout (5 s by default), so the last word can take up
  to four timeouts: keyer stop, PTT off and two reads, about 20 s.
- **cat-server:** `BrokerWorker::run_until` (Linux and Windows) returns
  the session instead of dropping it.

### Added

- `RigctlRadio::keyer_stop_supported` and `RigctlRadio::stop_keyer`
  (defaults: `false`, unsupported).
- `ServerConfig::allow_raw_keyer_text` (default `false`).
- `cat_rigctl::keyer_text_refusal`, the check the listeners use.
- `cat_framework::wire_format::CatWireFormat::TEXT_FRAMES` (default
  `false`; `true` for `AsciiLineFormat`).
- `cat_server::BrokerHandle::filtered` and `cat_server::SubmitFilter`: a
  handle that refuses frames by their content.
- `CatClient::into_session` and `Broker::into_session`.
