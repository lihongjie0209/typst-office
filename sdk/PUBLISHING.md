# Building the registry packages

The CLI workspace keeps the upstream crate names and Git dependencies.
The SDK staging step generates a standalone Cargo workspace using registry
dependencies. Run from the checkout root with Python 3.11+, Git and Rust 1.96.

```sh
python3 -m pip install toml==0.10.2
stage=$(mktemp -d)
python3 sdk/package.py "$stage"
cd "$stage"
cargo test --workspace --locked
cargo publish --workspace --dry-run --locked
```

The generator keeps macros, utilities, syntax and library as separate
packages, with exact versions shared by the SDK. Other compiler stages are
private Rust modules. The package includes the Apache-2.0 Codex line-break
helper from commit 2e43ab9 and a compatibility patch for Krilla 0.8.2.
Review the patch when updating either the compiler or Krilla.

For a new version, update VERSION in sdk/package.py, regenerate the staging
workspace and run Cargo there without --locked to refresh the lockfile.
Copy the resulting Cargo.lock back to sdk/registry.lock. Review changes and
repeat the locked checks in a fresh staging directory. After release approval
and Cargo login, run `cargo publish --workspace --locked` from that directory.
CI does not upload to crates.io. After publication, verify a separate project
using only the public registry dependency and no path overrides.
