# Contributing to VoltTick

Thank you for your interest in contributing to **VoltTick**!

## Branching Rules
- `main` is always kept green and releasable.
- Create feature branches from `main` using descriptive names:
  - `feat/<short-description>`
  - `fix/<short-description>`
  - `docs/<short-description>`
  - `chore/<short-description>`

## Commit Conventions
We follow [Conventional Commits](https://www.conventionalcommits.org/):
- `feat(core): add Intel RAPL energy counter reader`
- `fix(tui): handle zero-wattage idle candles`
- `docs: update hardware telemetry notes`

## Pull Request Guidelines
1. Ensure `cargo fmt --check` passes.
2. Ensure `cargo clippy --workspace --all-targets -- -D warnings` passes.
3. Ensure `cargo test --workspace` passes.
4. Update `CHANGELOG.md` under `[Unreleased]` for user-facing changes.
