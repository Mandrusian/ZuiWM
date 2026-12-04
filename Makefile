PREFIX ?= /usr/local
CARGO ?= cargo
BIN = target/release/zuiwm

.PHONY: all install

all:
	$(CARGO) build --release

# Built only if missing, so "sudo make install" after "make" never runs cargo.
$(BIN):
	$(CARGO) build --release

install: $(BIN)
	install -d "$(DESTDIR)$(PREFIX)/bin" "$(DESTDIR)$(PREFIX)/share/xsessions"
	install -m 755 $(BIN) scripts/startzui "$(DESTDIR)$(PREFIX)/bin"
	install -m 644 data/zuiwm.desktop "$(DESTDIR)$(PREFIX)/share/xsessions"
