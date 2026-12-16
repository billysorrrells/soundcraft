# BILLO RUST ONE — Super DAW
A branded integration fork of SoundCraft v0.21.0. This branch is source code, not a compiled release.

## Current source integrations
- Preserve the complete upstream Rust DAW, project format and built-in engine command registry.
- Native Channel Rack button in the existing MIDI editor: four GM-pitch rows, 16 steps, velocity, swing, loop-to-clip-end, preview and undoable append.
- Marbble-derived MIT pattern schema (64 rows/steps, per-row rates, ties, gate, solo/mute) converted to bounded native MIDI ticks. Pattern apply uses ordinary MIDI notes; independent persistent pattern-region objects are not implemented.
- Pinned Bravoh Rust dependency. Inspect FLP, LogicX, ALS and RPP metadata locally and emit an optional SoundCraft script for **empty** named audio/instrument tracks. Full playable projects, notes, plugin states, media links and routing are not imported.
- Branded native window title and WASM loader title. Original engine identity, file extensions, application ID and attribution preserved. Startup upstream update checks disabled for this fork; isolate configuration before running alongside the original app.

## Build/verification
Requires Rust 1.95.0 and the upstream build prerequisites. From the repository root:
```sh
cargo test --locked -p soundcraft-engine billo_tests
cargo check --locked -p soundcraft
cargo run --locked -p soundcraft --release
cargo test --manifest-path tools/billo-import/Cargo.toml
cargo run --manifest-path tools/billo-import/Cargo.toml -- inspect /path/to/project.flp
cargo run --manifest-path tools/billo-import/Cargo.toml -- track-script /path/to/project.logicx > imported-tracks.txt
soundcraft-cli script imported-tracks.txt --inspect
```
Review the script before running it. Only trusted local projects; parser sandboxing and real-format import fixtures are outstanding. The parser tool has an independent Cargo workspace; generate and review its dependency lock before shipping. Browser build uses the upstream Trunk build workflow.

Native tests and CI workflow are authored but no successful Rust compilation has been observed in this session. No installation, public deployment or production release.

## Next integration gates
1. Compile native and WASM; run the native pattern tests and real DAW UI playback/undo/bounce tests.
2. Port existing Billo Sound rack to track/aux/master inserts using the new engine API, verify actual processor parity and plugin licenses.
3. Bridge the Billo Production Engine session schema and FilmCraft/ClipSpec interchange, retaining original media and reversible edits.
4. Test native plugin scanning and latency compensation; use Transit as a reference rather than wholesale merging conflicting audio engines.
5. Add true project migration using verified format fixtures; report unrecoverable features instead of inventing them.
6. Validate live comedy separation and restoration, full-length performance, release manifest and rollback via Billo Release Gate.
7. Apply full design system, separate app identity/configuration, signed builds, commercial onboarding and billing after technical verification.

## Credits
SoundCraft: upstream MIT/Apache-2.0 licenses preserved. Marbble: MIT notice in licenses/Marbble-MIT.txt. Bravoh: MIT notice in licenses/Bravoh-MIT.txt. See billo-upstreams.json for pinned provenance. No AGPL/GPL code copied; Synkopa and ProWave studied as workflow references. Commercial redistribution requires dependency and asset license review.
