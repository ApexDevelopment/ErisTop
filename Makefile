CARGO ?= cargo
PREFIX ?= /usr/local
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share/etop

.PHONY: all build release install uninstall test check clippy fmt clean

all: release

build:
	$(CARGO) build

release:
	$(CARGO) build --release

install: release
	install -d "$(DESTDIR)$(BINDIR)"
	install -m 755 target/release/etop "$(DESTDIR)$(BINDIR)/etop"
	install -d "$(DESTDIR)$(DATADIR)/themes"
	cp -f themes/*.theme "$(DESTDIR)$(DATADIR)/themes/"

uninstall:
	rm -f "$(DESTDIR)$(BINDIR)/etop"
	rm -rf "$(DESTDIR)$(DATADIR)"

test:
	$(CARGO) test

check:
	$(CARGO) check --all-targets

clippy:
	$(CARGO) clippy --all-targets

fmt:
	$(CARGO) fmt --all

clean:
	$(CARGO) clean
