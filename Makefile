fmt-check:
	cargo fmt --check

lint:
	cargo clippy --all-targets --all-features -- -D warnings

test:
	cargo test --all-features

deny:
	cargo deny check

check: fmt-check lint test deny

build:
	cargo build --all-features

install:
	cargo install --path . --locked