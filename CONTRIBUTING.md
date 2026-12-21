# Contributing to Beebeeb Pass

Thanks for your interest in contributing to Beebeeb Pass.

## Prerequisites

- Rust (stable toolchain, edition 2024) with `wasm32-unknown-unknown` and `wasm-pack` for the web and extension builds
- [Bun](https://bun.sh) for `ui/`, `web/` and `extension/`
- A Mac with Xcode and `xcodegen` for `ios/`; Windows for the Windows installer

Per-client build commands are in [docs/building.md](docs/building.md).

## Code quality checks

Run these before submitting a pull request, for the part you changed:

```sh
cargo fmt -- --check
cargo clippy --workspace --locked -- -D warnings
cargo test --workspace --locked
cd extension && bun install && bunx tsc --noEmit && bun test
```

The e2e crate and the device tests need a beebeeb server, which is not public. They are run by beebeeb before a release.

## Rules that apply here

- Encryption happens on the device, through beebeeb core. No client implements its own crypto.
- No US services in the data path.
- A feature exists on every platform where it can, and behaves the same on each.

## Pull request process

1. Fork the repository and create a feature branch from `main`.
2. Make your changes, ensuring the checks above pass.
3. Write or update tests for your changes.
4. Open a pull request with a clear description of what and why.

## Contributor license

Beebeeb does not require a separate Contributor License Agreement at this time.
By opening a pull request, you confirm you have the right to submit the work and
agree that it is licensed under AGPL-3.0-or-later.

## Security

If you discover a security vulnerability, **do not open a public issue**. Email [security@beebeeb.io](mailto:security@beebeeb.io) instead. See [SECURITY.md](SECURITY.md) for details.

## License

By contributing, you agree that your contributions will be licensed under the [AGPL-3.0-or-later](LICENSE).
