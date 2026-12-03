# Contributing to Sion

Use English for new code comments, API documentation and contribution descriptions.
When changing existing code, translate its French comments and remove obsolete notes.
Explain invariants, platform constraints and the reason for non-obvious behavior;
keep useful links and examples, and avoid narrating what the code already says.

Do not rename persisted keys, Matrix event fields or Tauri command identifiers
just to change their language: these names are compatibility contracts.
Keep user-facing text in `public/locales/` and update both French and English.

Before submitting a change, run the checks relevant to it:

```bash
bun install --frozen-lockfile
bun run code:check
bunx tsc -b
bun run lint
bun run test
cd src-tauri
cargo test --locked --workspace --lib -j4
```

Knip checks unused frontend files, exports and dependencies. Confirm dynamic
imports and CSS usage before removing a reported item. Rust's `dead_code` lint
checks each compiled target; verify other platforms and features before deleting
native code. Keep platform-specific exceptions narrow and explain their purpose.

Patched dependencies are not forks. Each `vendor/` directory listed in
`vendor-patches/vendor.toml` is generated from the crates.io release (version and
SHA-256) plus the patches in `vendor-patches/<consumer>/<crate>/`, applied in order.
These directories are not tracked by git: the build scripts, CI and the hooks in
`.githooks/` run `build-scripts/vendor-patches.py ensure`, which generates what is
missing or out of date. Run it yourself after cloning before calling cargo or
opening the project in an IDE. To change a dependency, edit its `vendor/`
directory, build and test, turn the change into a patch with
`vendor-patches.py diff`, then `apply` and `check`. `ensure` leaves your edits
alone until the patches change; then it saves them in `target/vendor-backup/`
before regenerating. Keep one topic per patch, with a header saying why and
whether upstream has it.
`vendor-patches.py outdated` lists newer releases and `update` moves to the
latest one and re-applies the patches; a patch that no longer applies is ported,
or deleted when upstream fixed the issue. Vendor source, generated files and
downloaded models are separate from Sion-owned code metrics.

Contributions are dual-licensed under MIT and Apache-2.0, as described in README.md.
