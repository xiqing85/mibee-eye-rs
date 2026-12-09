# Changelog

Notable changes to MiBee Eye (Rust implementation) are documented here.

## [Unreleased]

### Added

- **Motion detection is wired**: with `[motion] enabled`, the service samples the
  shared YUV frame at 5 fps, runs the existing frame-delta detector
  (sensitivity / min_area / cooldown from config) and publishes an `alarm` SSE
  event with `source: "motion"`, bbox and score. No new event name or SPEC
  change; camera modes without a YUV source log one honest warning.

### Fixed

- **Remote storage backends are complete**: S3 (`ListObjectsV2` /
  `DeleteObject`) and WebDAV (`PROPFIND` / `DELETE`) now implement
  `list`, `delete` and `cleanup_expired` instead of returning config
  errors. Retention comes from `S3_RETENTION_DAYS` /
  `WEBDAV_RETENTION_DAYS` (default 7); objects without this backend's
  `{millis}_{seq}.m4v` timestamp prefix are never deleted. WebDAV
  multistatus parsing uses `quick-xml` 0.41.
- **Camera capture retries back off and stop flooding the journal**: a
  stuck sensor (OV5647 I²C `-EIO`) used to retry every second forever,
  burning a full core. The capture pump now uses exponential backoff
  (1 s → 30 s, reset on the first good frame), logs only at 1/2/4/8/…
  consecutive failures, and exports
  `mibee_camera_consecutive_failures` on `/metrics`.
- **Dependency security**: `rust-s3` 0.37 → 0.39 (drops the vulnerable
  `quick-xml` 0.38), plus updated `rustls`, `rustls-webpki`, `serde_json`,
  `url`, `crypto-bigint`, `ctutils` and `tokio`. `cargo audit` now reports
  no vulnerabilities (unmaintained-crate warnings remain). New
  `make audit` target.

### Added

- **Thermal GB channel** (dual-spectrum "plan A", gb28181-rs 0.14.1): new
  `[gb28181_thermal]` section runs a second GB28181 device instance that
  streams the rendered MLX90640 view (ironbow + temperature OSD →
  openh264 320×240, default 4 fps / 300 kbps / IDR 12) with catalog
  `PhotoelectricImagingType = 2`, independent device ID (default reuses
  the retired thermal device number 34020000001320000003) and SIP port
  5061; platform coordinates and the SIP password inherit from
  `[gb28181]`. Needs `[thermal] enabled`; sensor loss freezes the last
  grid instead of dropping the stream; both instances deregister
  (REGISTER Expires: 0) on SIGTERM/restart.
- **Temperature over-limit alarm** (rs#3 M4): new `[thermal.alarm]`
  section — sustained-above-threshold edge (sustain window + hysteresis
  + cooldown) sends a GB alarm NOTIFY from the thermal GB instance:
  `AlarmMethod=2` + `AlarmType=4`（高温报警, 2022 A.2.5.5 code table）+
  configurable `AlarmPriority` (default 1 = 火警级). Untrusted readings
  hold the state machine (a lost sensor neither fires nor clears).
- **GB28181 transport parity package** (gb28181-rs 0.13.0, onvif-device-rs 0.9.0 — crates.io): catalog
  and record answers now paginate over multiple MESSAGEs (A.2.6.1/4),
  negotiated REGISTER expiry, CANCEL handling, platform-silence
  detection and honest Subscription-State come in automatically; new
  opt-in transports `tcp-out` (device dials the platform, full
  register/keepalive lifecycle with redial), `tls` and `tls-listen`
  (SIPS, behind the new `tls` build feature), plus `multicast_ttl` and
  `extra_channels` library config keys; `MIBEE_EYE_GB28181_TRANSPORT`
  accepts all five transport values.
- **OTLP call-chain span export** (SPEC v1 §3.3 + appendix A #37): new
  `[observability] otlp_endpoint` config key (default empty = off). When
  set, a tracing→OTLP gRPC subscriber exports spans for HTTP requests
  (W3C `traceparent` adopted as parent), RTSP sessions, GB28181
  registration cycles, AI inference and recording segments to external
  collectors (Jaeger/Tempo/SigNoz). Off = span macros are no-ops.
- Wired previously-dead `AppMetrics` counters to real call sites:
  RTSP connections, ONVIF requests (by SOAP action), storage segments,
  motion events, camera errors, active subscribers (the dead handle
  struct itself is gone — call sites emit directly).

### Fixed

- `[logging] level` is now honoured as the logger's default filter
  (previously only `RUST_LOG` applied; the config key was never wired).

> **Release cadence** — minor versions (x.y.0, capability packages) are
> synchronized with the Go implementation
> ([mibee-eye-go](https://github.com/xiqing85/mibee-eye-go)): same
> version number, same day, cross-linked notes. Patch versions (fixes
> only) are independent — either repo may publish its own patch number.
> A v0.3.0 tag published on 2026-09-14 for this repo alone was deleted
> the same week; everything below `Unreleased` ships with the
> synchronized v0.3.0 (headline scope: complete GB/T 28181-2022
> device-role coverage — see
> [docs/roadmap-v0.3.0.md](docs/roadmap-v0.3.0.md)).

## [0.5.0] — 2026-09-29

Synchronized minor release with [mibee-eye-go](https://github.com/xiqing85/mibee-eye-go/releases/tag/v0.5.0) and [mibee-eye-notebook](https://github.com/xiqing85/mibee-eye-notebook/releases/tag/v0.5.0) (same version, same day).


### Added

- **ONVIF Media service completion** (onvif-device-rs 0.8): the
  video-encoder configuration family (`GetVideoEncoderConfigurations`,
  `GetVideoEncoderConfiguration`, `GetVideoEncoderConfigurationOptions`,
  `SetVideoEncoderConfiguration`, guaranteed instances), honest empty
  audio/OSD sets, and the media capabilities answer. Encoder writes land
  in the shared media store both media faces read; the capture pipeline
  applies new parameters on restart (logged INFO, never silently
  claimed).
- **`SetSynchronizationPoint` drives the IDR latch**: the ONVIF "make
  the next frame a keyframe" request raises the same on-demand flag the
  GB28181 `IFrameCmd` control uses, on both the Media1 and Media2 faces.
- **ONVIF Media2 service** (ver20/media, the Profile-T entry path) on
  `/onvif/media2_service`, gated by the new `[onvif] media2_enabled`
  config key (default `true`; `false` restores the pre-Media2 wire
  bytes exactly).
- **ONVIF Imaging face**: `GetImagingSettings` / `SetImagingSettings` /
  `GetOptions` / `Move` / `Stop` / `GetMoveOptions` over an honest
  in-memory parameter store (reads reflect writes; the fixed-focus
  OV5647 has no motor, focus commands acknowledge without acting).
- **PTZ service completion**: configuration options, `SetConfiguration`,
  home position (`GotoHomePosition` / `SetHomePosition`),
  `SendAuxiliaryCommand` and the capabilities answer join the existing
  eleven actions.
- **Device service completion with host hooks**:
  `SetSystemDateAndTime` is observed and logged but never adjusts the
  system clock (network commands do not re-clock this device — same
  policy as the SIP-Date watcher); `SystemReboot` /
  `SetSystemFactoryDefault` are refused as effects and counted;
  `GetSystemLog` / `GetSystemSupportInformation` return real
  application summaries (version, uptime, camera line); `GetUsers`
  lists the configured WS-Security account; the scopes / hostname /
  discovery-mode / network-read / user-management family answers.
- **HTTP Digest transport auth** (RFC 7616 subset: MD5, `qop="auth"`)
  alongside WS-Security, gated by the new `[onvif] http_digest` config
  key (default `false` — existing deployments' challenge bytes
  unchanged).
- **ONVIF IP address filter**: the new `[onvif] ip_filter` allow-list
  (IPv4 / CIDR entries; empty = no filtering) gates the SOAP listener
  per connection (403 before any processing) and backs the
  `Get/Set/Add/RemoveIPAddressFilter` SOAP ops through one shared
  state; an empty default `AccessPolicy` store serves
  `Get/SetAccessPolicy`.
- **Events push interface** (wsnt:Subscribe → Notify POSTs to the
  consumer): obtained with zero product code on top of the existing
  `enable_events()` wiring — covered by the new wire tests.

### Changed

- **onvif-device-rs pin** `1826726` → `02228fd`: the 0.8 completion
  batches (device/media/PTZ/imaging, Media2, wsnt push, HTTP Digest +
  IP filter + AccessPolicy) plus the GetServices/GetScopes WSDL shape
  fixes (`Service` elements are direct children of
  `GetServicesResponse`; `GetScopes` answers the `tds:Scopes` /
  `tt:ScopeDef` / `tt:ScopeItem` form).
- **ONVIF server assembly extracted** from `main.rs` into
  `src/onvif_glue.rs::wire_onvif_server` (single wiring point shared
  with `tests/onvif_wire.rs`, so the integration tests exercise exactly
  the registration the product ships). The byte-stable NVR contract
  responses (GetProfiles / GetStreamUri → MediaUri → Uri, snapshot URI,
  capabilities advertisement) are pinned unchanged by the new tests.

## [0.4.0] — 2026-09-27

Synchronized minor release with [mibee-eye-go](https://github.com/xiqing85/mibee-eye-go/releases/tag/v0.4.0) and [mibee-eye-notebook](https://github.com/xiqing85/mibee-eye-notebook/releases/tag/v0.4.0) (same version, same day).

### Added

- **Low-resolution bandwidth-saving substream** (SPEC appendix A #20): a
  second hardware-encoded H.264 session (default 640×360 / 400 kbps,
  `fps 0` = follow main rate) on RTSP `/sub`, the ONVIF sub profile and
  the web player's quality toggle.
- **Device-level rotation baked into the stream** (SPEC appendix A #19):
  90°/270° transpose in-process ahead of the M2M encoder; negotiated
  OUTPUT stride honored when feeding the hardware encoder.
- **Graceful deregistration**: SIGTERM and the web restart flow send
  `REGISTER Expires: 0` before exit (parity with the Go and notebook
  twins) — the platform sees the device go away in seconds.
- **SIP-Date drift observation** (GB/T 28181-2022 §9.10.2): a three-state
  latch warns on >5 s platform-clock drift (parity with notebook).
- **Seamless MSE reconnect**: the live view's media timeline survives
  connection drops without the 30 s stall.
- **Alarm events end to end**: rising-edge alarm SSE (SPEC v1 §6) with
  web toasts, and AI motion alarms exposed as ONVIF Pull-Point
  MotionAlarm events (GetCapabilities advertises the events service).
- Tagged releases are gated on the embedded web UI matching
  `mibee-eye-webui@main` byte-for-byte.

### Fixed

- Device-level serial fallback: an empty serial no longer breaks NVR
  stable-id dedup.
- Duplicate test attribute broke the all-features clippy job.
- Shared frontend: explicit username login field, mobile toolbar wrap
  (390 px layouts), live-view rotate button, substream quality toggle,
  and the AI model panel envelope fix (model select no longer empty).

### Dependencies

- gb28181-rs / onvif-device-rs moved to released crates.io versions;
  onvif-device-rs carries the quick-xml 0.41 security migration
  (RUSTSEC-2026-0194/0195).

### Added

- **Low-resolution bandwidth-saving substream** (`[camera.substream]`,
  SPEC appendix A #20, default off): a second H.264 encoder session fed
  by the downscaled main capture (640x360@15 / 400 kbps defaults; both
  hardware V4L2 M2M and openh264 paths) — RTSP `/sub` mount, ONVIF `sub`
  profile (GetStreamUri routes by ProfileToken via onvif-device-rs
  multi-profile support, git pin 1826726), web
  `/api/cameras/0/stream.sub.mse` + `capabilities.substream`. Rotation,
  flips and the watermark are already baked into the tapped frames, so
  the substream inherits them. Main stream, recording, GB28181 and AI
  are untouched; the tap is bounded and drop-on-full (a stalled sub
  encoder never stalls the main pipeline).
- **MSE init segment carries the real (post-rotation) resolution**: the
  fMP4 init segment's track dimensions were hardcoded 1280x720, so the
  browser reported `videoWidth/videoHeight` of a landscape box even for
  rotated (portrait) streams — playback worked but every consumer of the
  element's dimensions (UI layout, canvas overlays, tests) saw the wrong
  geometry. The init segment now uses `camera.effective_dims()`.
- **Device-level rotation baked into the stream** (SPEC v1 appendix A
  #19): `camera.rotation` (0 | 90 | 180 | 270, clockwise degrees) now
  rotates the captured YUV frames before encoding — effective for every
  consumer (RTSP, ONVIF, GB28181, recordings, snapshots, AI), with 90/270
  swapping the announced resolution (encoder config, ONVIF Profile S,
  `/api/status`). Applied before `hflip`/`vflip`; 180° composes into the
  flip pass at zero extra cost. Previously this key was a display-only
  CSS convention on the web UI — that path is retired (the frontend ships
  in the same change). Validation: quarter turns only, and even capture
  dimensions required for 90/270 (4:2:0 chroma re-layout). Restart to
  apply.
- **Device serial fallback** (issue #43): an empty `device.serial_number`
  no longer reaches `GetDeviceInformation` — after config/env, the boot
  probes a device-level, interface-independent identity (Raspberry Pi
  `/proc/cpuinfo` `Serial`, else the Linux machine-id, both documented
  locations) and logs the effective value. MACs are deliberately NOT
  used (dual-homed boards would flip identity); probe failure keeps the
  configured value with a warning.
- **ONVIF Pull-Point events service** (onvif-device-rs 0.7): AI motion
  alarms now also publish as `tns1:VideoSource/MotionAlarm` while an NVR
  holds a pull-point subscription — the same accepted rising edge (edge +
  AlarmReport gate + cooldown) that feeds the GB alarm NOTIFY and the
  SPEC v1 §6 `alarm` SSE event. New config key `onvif.events_enabled`
  (default `true`, restart to apply). The `alarm` SSE event is now
  advertised with AI enabled instead of requiring GB28181 — the alarm
  bridge fans out to all three channels regardless of which protocol
  servers run.

- **`storage-webdav` / `storage-s3` / `storage-smb` features wired up** —
  the three `StorageBackend` implementations compiled behind these flags
  referenced crates that were never declared in `Cargo.toml`, so enabling
  any of them failed the build (and kept `cargo clippy --all-features`
  red; CI only exercised default features, which is why it went
  unnoticed). They now build and their mock-HTTP test suites pass:
  optional deps `reqwest` (rustls, no OpenSSL) and `rust-s3` 0.37
  (path-style addressing for self-hosted S3-compatible endpoints,
  library-internal retries disabled so the module's documented
  exponential-backoff retry contract is the only policy). CI gains an
  `all-features` job (clippy `--all-features --all-targets` + storage
  tests) so optional features cannot rot silently again. The backends
  remain library-surface opt-ins: the GB28181 recorder still writes local
  disk directly. Two latent test-fixture bugs fixed with evidence: mock
  paths assumed second-based keys while `build_key` emits milliseconds
  (`12345000_00000.m4v`), and the retry-then-success mocks needed
  `up_to_n_times(1)` (wiremock `expect()` verifies but does not limit
  matching).
- **armv7 release target unblocked** — the ILP32 compile failure in
  gb28181-rs (`tm_gmtoff` width, upstream
  [gb28181-rs#55](https://github.com/mickeyzzc/gb28181-rs/issues/55)) is
  fixed upstream and consumed via a git pin (`fc049b8`, unreleased there —
  per the merge-≠-release cadence); `armv7-unknown-linux-musleabihf` joins
  the release matrix with the synchronized v0.3.0. Local cross-build verified
  (full feature set, statically linked ~5 MB). No 32-bit hardware in the
  test fleet — treat the armv7 artifact as software-encode oriented
  (boards with a V4L2 M2M encoder are untested on 32-bit).

## [0.2.0] — 2026-09-13

### Added

- **Multi-board support** — the service is no longer Raspberry Pi specific.
  New `[camera]` keys `encoder` (`auto` / `hardware` / `software`, default
  `auto`) and `encoder_device` (default `/dev/video11`) select the H.264
  encoding path: V4L2 M2M hardware encoder when the probed node is capable,
  automatic fallback to the in-process software encoder otherwise
  (`camera.encoder = hardware` fails fast with diagnostics instead of
  falling back).
- In-process **openh264 software encoder** (feature `software-encoder`,
  on by default) — boards without a V4L2 M2M encoder node (x86 boxes, NAS,
  most arm SBCs) work out of the box; verified on real aarch64 hardware.
- Release artifacts for `aarch64-unknown-linux-gnu`,
  `aarch64-unknown-linux-musl` and `x86_64-unknown-linux-musl`
  (armv7 is blocked upstream on
  [gb28181-rs#55](https://github.com/mickeyzzc/gb28181-rs/issues/55)).
- `bench/rpi-bench.sh` — on-device benchmark script to reproduce the
  indicative footprint numbers from the README.

### Changed

- Repository renamed **mibee-eye-raspi-rs → mibee-eye-rs** (multi-board
  scope); binary and service names stay `mibee-eye-raspi-rs` for
  drop-in upgrades. Old URLs redirect.
- Relicensed **CC BY-NC 4.0 → Apache-2.0** (NOTICE carries the
  MediaMTX-MIT / Noto-OFL / openh264-BSD-2 third-party notes).

### Known issues

- The startup banner of the 0.2.0 binaries prints `v0.1.0` (hardcoded
  string); fixed on `main` by deriving from `CARGO_PKG_VERSION`.

## [0.1.0] — 2026-09-13

Initial public release (shipped under CC BY-NC 4.0; see 0.2.0 for the
Apache-2.0 relicense).

### Capabilities

- ONVIF Profile S device: Device/Media/Imaging SOAP services + WS-Discovery
  (port 8080), powered by onvif-device-rs
- GB28181 device: SIP registration (UDP/TCP), digest auth, Catalog /
  DeviceInfo / RecordInfo queries, live / playback / download RTP-PS
  streaming, SIP INFO playback control (pause/resume/seek/speed), platform
  snapshot commands — powered by gb28181-rs
- GB 35114 A-level (optional): SM2 certificate REGISTER auth + keyed-SM3
  integrity (feature `gb35114`)
- RTSP server (port 8554, RTP over TCP interleaved or UDP) and RTMP push
- Continuous local recording: H.264 segments + `index.jsonl`, retention and
  storage caps; GB28181 playback source
- Embedded SPEC v1 web admin UI (port 8088): cookie-session + CSRF auth,
  live preview, partial-merge config API, SSE events
- OSD watermark (text + real-time clock) burned into every output
- AI detection (optional, feature `ai`): NanoDet-Plus ONNX on shared
  pre-encode frames, model registry with runtime switch, fail-open
  capability gating
- Snapshot via HTTP GET
