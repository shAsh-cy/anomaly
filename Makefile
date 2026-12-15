# Gates: check-fast (about 2 minutes), check, full. See CONTRIBUTING.md.
SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c
export PATH := $(HOME)/.cargo/bin:$(HOME)/.local/bin:$(PATH)
CARGO ?= cargo

NODE_TARGETS := ts-check wasm coverage dup audit generated e2e worker-tests fuzz-smoke bench-ui

.PHONY: node-deps check-fast check full gen fmt rust-lint rust-unit ts-check integration wasm script-tests \
        enumerate-bounded enumerate-wide differential coverage dup deny audit generated \
        e2e random-1m fuzz-smoke planted-small planted-table bench bench-smoke bench-ui worker-tests

check-fast: rust-lint rust-unit ts-check

# Node dependencies for the workspace (web, Worker, scripts), installed
# from package-lock.json when it is newer than the last install.
node_modules/.package-lock.json: package-lock.json
	npm ci --prefer-offline --no-audit --no-fund

node-deps: node_modules/.package-lock.json

check: check-fast script-tests integration wasm enumerate-bounded differential coverage dup deny audit generated

full: check e2e enumerate-wide random-1m fuzz-smoke planted-small bench-smoke worker-tests

fmt:
	$(CARGO) fmt --all

rust-lint:
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

rust-unit:
	$(CARGO) test --workspace --locked -q

ts-check:
	npm run --silent typecheck
	npm run --silent lint
	npm run --silent test

script-tests:
	scripts/gate/scripts.sh

integration:
	scripts/gate/integration.sh

wasm:
	scripts/gate/wasm.sh

enumerate-bounded:
	scripts/gate/enumerate.sh bounded

enumerate-wide:
	scripts/gate/enumerate.sh wide

random-1m:
	scripts/gate/enumerate.sh random

differential:
	scripts/gate/differential.sh

coverage:
	scripts/gate/coverage.sh

dup:
	npx --no-install jscpd

deny:
	$(CARGO) deny --locked check

audit:
	npm audit --omit=dev

generated:
	$(CARGO) test -q -p anomaly-history --test generated
	scripts/gate/generated.sh

gen:
	ANOMALY_BLESS=1 $(CARGO) test -q -p anomaly-history --test generated

e2e:
	scripts/gate/e2e.sh

fuzz-smoke:
	scripts/gate/fuzz.sh smoke

planted-small:
	scripts/gate/planted.sh small

planted-table:
	scripts/gate/planted.sh full

bench:
	scripts/gate/bench.sh full

bench-ui:
	scripts/gate/bench-ui.sh

bench-smoke:
	scripts/gate/bench.sh smoke

worker-tests:
	scripts/gate/worker.sh

$(NODE_TARGETS): node-deps
