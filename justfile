# Repository gate: the checks .github/workflows/ci.yml runs on main, in the same order.
ci: pr coverage

# The pull request gate: everything but the coverage run, which CI runs on main, nightly and on demand.
pr: fmt clippy test audit

fmt:
    cargo fmt --all -- --check

clippy:
    cargo clippy -- -D warnings

test:
    cargo test --workspace --all-features

audit:
    cargo audit

# Ratchet at the current floor; raising it to 80 is tracked in moabualruz/ricecoder#17.
coverage:
    cargo tarpaulin --engine llvm --timeout 600 --workspace --all-features --fail-under 65
