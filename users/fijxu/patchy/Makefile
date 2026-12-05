.PHONY: build build-static run fmt lint typer clean check-shards test container

PROGRAM_NAME=patchy

ESBUILD := $(shell command -v esbuild 2>/dev/null)

build: check-shards
ifeq ($(ESBUILD),)
	crystal build src/$(PROGRAM_NAME).cr -s -p -t --release --error-trace --warnings all
else
	@echo "Minifying JS files"
	esbuild "./public/-/assets/js/*" --color=false --sourcemap --minify --outdir="./public/-/assets/js-m"
	crystal build src/$(PROGRAM_NAME).cr -s -p -t --release --error-trace --warnings all -Dpatchy_minified_js
endif

build-static: check-shards
	crystal build src/$(PROGRAM_NAME).cr -s -p -t --release --error-trace --warnings all --static

run: check-shards
	crystal build src/$(PROGRAM_NAME).cr -s -p -t -d --error-trace
	./$(PROGRAM_NAME)

check-shards:
	shards check

# dprint-fmt and ameba come from the Nix dev shell.
fmt:
	dprint-fmt

lint:
	ameba

test:
	crystal spec --error-trace

typer:
	./bin/typer --progress --stats ./src/$(PROGRAM_NAME).cr src

container:
	nix build --out-link container-image '.#"fijxu/patchy/container"'
	docker load < container-image

clean:
	rm -rf data
	rm -f patchy
